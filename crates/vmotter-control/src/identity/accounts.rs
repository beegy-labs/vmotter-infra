use super::auth::{self, Role};
use anyhow::Result;
use postgres::{GenericClient, Transaction};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub(crate) struct Session {
    pub user_id: Uuid,
    pub role: Role,
    pub storage_key: Option<String>,
    pub read_only: bool,
}

// The installation login already owns the default account. Reuse its audit
// identity and its existing password store, including for sessions issued before
// an upgrade. Never promote a similarly named managed or shared account.
pub(crate) fn installation_admin(db: &mut postgres::Client) -> Result<Uuid> {
    let mut tx = db.transaction()?;
    let id = auth::audit_actor(&mut tx, None)?;
    let scope = crate::jobs::DEFAULT_PROJECT;
    tx.execute(
        "INSERT INTO vmotter.users(id,username,legacy_project)
         SELECT $1,'admin',id FROM vmotter.account_keys
         WHERE id=$2 AND owner='admin' AND personal_owner_id IS NULL
         ON CONFLICT DO NOTHING",
        &[&id, &scope],
    )?;
    tx.query_one(
        "SELECT 1 FROM vmotter.users
         WHERE id=$1 AND username='admin' AND legacy_project=$2 AND enabled FOR SHARE",
        &[&id, &scope],
    )?;
    tx.execute(
        "INSERT INTO vmotter.account_permissions(project_id,user_id,role)
         VALUES($1,$2,'operator') ON CONFLICT DO NOTHING",
        &[&scope, &id],
    )?;
    tx.commit()?;
    Ok(id)
}

pub(crate) fn managed_cookie(cookie: Uuid) -> bool {
    cookie.get_version_num() == 8
}

fn session_cookie() -> Uuid {
    let mut bytes = *Uuid::new_v4().as_bytes();
    bytes[6] = (bytes[6] & 0x0f) | 0x80;
    Uuid::from_bytes(bytes)
}

pub(crate) fn session(client: &mut impl GenericClient, key: &[u8; 32]) -> Result<Option<Session>> {
    let row = client.query_opt(
        "SELECT user_id,installation_role,storage_key,role
         FROM vmotter.authenticated_accounts
         WHERE token_hash=$1 AND expires_at>clock_timestamp()",
        &[&&key[..]],
    )?;
    Ok(row.map(|row| {
        let storage_key: Option<String> = row.get(2);
        let role = if storage_key.is_some() {
            Role::Console
        } else if row.get::<_, &str>(1) == "admin" {
            Role::Admin
        } else {
            Role::Viewer
        };
        Session {
            user_id: row.get(0),
            read_only: role == Role::Viewer || row.get::<_, Option<&str>>(3) == Some("viewer"),
            role,
            storage_key,
        }
    }))
}

fn start_session(tx: &mut Transaction<'_>, user: Uuid, management: bool) -> Result<Uuid> {
    let cookie = session_cookie();
    let hash = auth::session_hash(cookie);
    tx.execute(
        "DELETE FROM vmotter.account_sessions WHERE user_id=$1 AND expires_at<=clock_timestamp()",
        &[&user],
    )?;
    tx.execute(
        "INSERT INTO vmotter.account_sessions(token_hash,user_id,management,expires_at)
         VALUES($1,$2,$3,clock_timestamp() + interval '8 hours')",
        &[&&hash[..], &user, &management],
    )?;
    tx.execute(
        "DELETE FROM vmotter.account_sessions WHERE token_hash IN
         (SELECT token_hash FROM vmotter.account_sessions WHERE user_id=$1 ORDER BY expires_at DESC OFFSET 32)",
        &[&user],
    )?;
    Ok(cookie)
}

pub(crate) enum Login {
    Legacy,
    Rejected,
    Managed(Uuid),
}

pub(crate) fn login(
    tx: &mut Transaction<'_>,
    username: &str,
    password: &str,
    admin_surface: bool,
) -> Result<Login> {
    let Some(row) = tx.query_opt(
        "SELECT id,password_hash,installation_role,enabled FROM vmotter.users
         WHERE username=$1 AND legacy_project IS NULL FOR UPDATE",
        &[&username],
    )?
    else {
        return Ok(Login::Legacy);
    };
    if !row.get::<_, bool>(3) || !auth::verify_argon2(password, row.get(1)) {
        return Ok(Login::Rejected);
    }
    let user: Uuid = row.get(0);
    let installation_role: Option<&str> = row.get(2);
    if admin_surface != installation_role.is_some() {
        return Ok(Login::Rejected);
    }
    if !admin_surface && tx.query_opt(
        "SELECT 1 FROM vmotter.account_keys k
         JOIN vmotter.account_access m ON m.project_id=k.id AND m.user_id=k.personal_owner_id
         WHERE k.personal_owner_id=$1 FOR SHARE OF k,m", &[&user],
    )?.is_none() {
        return Ok(Login::Rejected);
    }
    Ok(Login::Managed(start_session(tx, user, admin_surface)?))
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum InstallationRole {
    Admin,
    Viewer,
}

impl InstallationRole {
    fn name(&self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::Viewer => "viewer",
        }
    }
}

#[derive(Serialize)]
pub(crate) struct User {
    id: Uuid,
    username: String,
    enabled: bool,
    installation_role: Option<String>,
    version: i64,
}

impl User {
    fn from_row(row: postgres::Row) -> Self {
        Self {
            id: row.get(0),
            username: row.get(1),
            enabled: row.get(2),
            installation_role: row.get(3),
            version: row.get(4),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Create {
    username: String,
    password: String,
    installation_role: Option<InstallationRole>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Update {
    pub version: i64,
    pub enabled: bool,
    pub installation_role: Option<InstallationRole>,
    pub password: Option<String>,
}

#[derive(Debug)]
pub(crate) enum Failure {
    Missing,
    Conflict,
    Invalid,
    Error(anyhow::Error),
}

impl From<anyhow::Error> for Failure {
    fn from(error: anyhow::Error) -> Self {
        Self::Error(error)
    }
}

impl From<postgres::Error> for Failure {
    fn from(error: postgres::Error) -> Self {
        if error.code() == Some(&postgres::error::SqlState::UNIQUE_VIOLATION) {
            return Self::Conflict;
        }
        Self::Error(error.into())
    }
}

fn password_hash(password: &str) -> Result<String, Failure> {
    if password.chars().count() < auth::PASSWORD_MIN_CHARACTERS
        || password.len() > auth::PASSWORD_MAX_BYTES
    {
        return Err(Failure::Invalid);
    }
    auth::hash_password(password).map_err(Failure::Error)
}

pub(crate) fn list() -> Result<Vec<User>> {
    Ok(crate::storage::connect()?
        .query(
            "SELECT u.id,u.username,u.enabled,u.installation_role,u.version
         FROM vmotter.users u WHERE u.legacy_project IS NULL ORDER BY u.username LIMIT 500",
            &[],
        )?
        .into_iter()
        .map(User::from_row)
        .collect())
}

fn audit(
    tx: &mut Transaction<'_>,
    actor: Option<Uuid>,
    resource: Uuid,
    action: &str,
    mut data: serde_json::Value,
) -> Result<()> {
    let actor = auth::audit_actor(tx, actor)?;
    data["actor_id"] = serde_json::json!(actor);
    tx.query_one(
        "SELECT vmotter.append_observation_journal('audit',NULL,$1,$2,NULL,$3)",
        &[&resource, &action, &data],
    )?;
    Ok(())
}

// Compatibility keys are deterministic and private. No client selects a key.
fn bind_owner(tx: &mut Transaction<'_>, user: &User) -> Result<(), Failure> {
    let key = format!("u-{}", user.id.simple());
    tx.execute(
        "INSERT INTO vmotter.account_keys(id,owner,personal_owner_id) VALUES($1,$2,$3)
         ON CONFLICT (personal_owner_id) DO NOTHING",
        &[&key, &user.username, &user.id],
    )?;
    tx.execute(
        "INSERT INTO vmotter.account_permissions(project_id,user_id,role)
         SELECT id,personal_owner_id,'operator' FROM vmotter.account_keys
         WHERE personal_owner_id=$1 ON CONFLICT DO NOTHING",
        &[&user.id],
    )?;
    Ok(())
}

pub(crate) fn create(input: Create, actor: Option<Uuid>) -> Result<User, Failure> {
    let name = input.username;
    if name.len() > 100
        || name.len() < 2
        || matches!(name.as_str(), "admin" | "viewer")
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        return Err(Failure::Invalid);
    }
    let hash = password_hash(&input.password)?;
    let role = input.installation_role.as_ref().map(InstallationRole::name);
    let mut db = crate::storage::connect()?;
    let mut tx = db.transaction()?;
    tx.query_one("SELECT pg_advisory_xact_lock(197011,7)", &[])?;
    let user = User::from_row(tx.query_one(
        "INSERT INTO vmotter.users(username,password_hash,installation_role) VALUES($1,$2,$3)
         RETURNING id,username,enabled,installation_role,version",
        &[&name, &hash, &role],
    )?);
    if role.is_none() {
        bind_owner(&mut tx, &user)?;
    }
    audit(
        &mut tx,
        actor,
        user.id,
        "user_created",
        serde_json::json!({
            "after": {"enabled": user.enabled, "installation_role": user.installation_role}
        }),
    )?;
    tx.commit()?;
    Ok(user)
}

fn locked_account(tx: &mut Transaction<'_>, user: Uuid, version: i64) -> Result<User, Failure> {
    tx.query_one("SELECT pg_advisory_xact_lock(197011,7)", &[])?;
    let user = tx
        .query_opt(
            "SELECT id,username,enabled,installation_role,version
         FROM vmotter.users WHERE id=$1 AND legacy_project IS NULL FOR UPDATE",
            &[&user],
        )?
        .map(User::from_row)
        .ok_or(Failure::Missing)?;
    if user.version != version {
        return Err(Failure::Conflict);
    }
    Ok(user)
}

fn revoke(tx: &mut Transaction<'_>, user: Uuid) -> Result<()> {
    tx.execute(
        "DELETE FROM vmotter.account_sessions WHERE user_id=$1",
        &[&user],
    )?;
    Ok(())
}

pub(crate) fn update(id: Uuid, input: Update, actor: Option<Uuid>) -> Result<User, Failure> {
    let hash = input.password.as_deref().map(password_hash).transpose()?;
    let role = input.installation_role.as_ref().map(InstallationRole::name);
    let mut db = crate::storage::connect()?;
    let mut tx = db.transaction()?;
    let prior = locked_account(&mut tx, id, input.version)?;
    if prior.enabled && prior.installation_role.as_deref() == Some("admin")
        && (!input.enabled || role != Some("admin"))
        && tx.query_opt("SELECT 1 FROM vmotter.users WHERE enabled AND installation_role='admin' AND id<>$1 LIMIT 1", &[&id])?.is_none() {
        return Err(Failure::Conflict);
    }
    let updated = User::from_row(tx.query_one(
        "UPDATE vmotter.users SET enabled=$2,installation_role=$3,password_hash=coalesce($4,password_hash),
             version=version+1 WHERE id=$1
         RETURNING id,username,enabled,installation_role,version",
        &[&id, &input.enabled, &role, &hash],
    )?);
    if role.is_none() && prior.installation_role.is_some() {
        bind_owner(&mut tx, &updated)?;
    }
    revoke(&mut tx, id)?;
    audit(
        &mut tx,
        actor,
        id,
        "user_permissions_changed",
        serde_json::json!({
            "before": {"enabled": prior.enabled, "installation_role": prior.installation_role},
            "after": {"enabled": updated.enabled, "installation_role": updated.installation_role},
            "password_rotated": hash.is_some()
        }),
    )?;
    tx.commit()?;
    Ok(updated)
}

#[derive(Serialize)]
pub(crate) struct Account {
    user_id: Uuid,
    username: String,
    read_only: bool,
}

pub(crate) fn current(key: &[u8; 32]) -> Result<Option<Account>> {
    let mut db = crate::storage::connect()?;
    let Some(active) = session(&mut db, key)? else {
        return Ok(None);
    };
    let row = db.query_one(
        "SELECT username FROM vmotter.users WHERE id=$1",
        &[&active.user_id],
    )?;
    Ok(Some(Account {
        user_id: active.user_id,
        username: row.get(0),
        read_only: active.read_only,
    }))
}

pub(crate) fn change_password(key: &[u8; 32], previous: &str, next: &str) -> Result<bool, Failure> {
    if previous.is_empty() || previous.len() > auth::PASSWORD_MAX_BYTES || previous == next {
        return Err(Failure::Invalid);
    }
    let hash = password_hash(next)?;
    let mut db = crate::storage::connect()?;
    let mut tx = db.transaction()?;
    let Some(active) = session(&mut tx, key)? else {
        return Ok(false);
    };
    let row = tx.query_one(
        "SELECT password_hash FROM vmotter.users WHERE id=$1 AND enabled FOR UPDATE",
        &[&active.user_id],
    )?;
    if !auth::verify_argon2(previous, row.get(0)) || session(&mut tx, key)?.is_none() {
        return Ok(false);
    }
    tx.execute(
        "UPDATE vmotter.users SET password_hash=$2,version=version+1 WHERE id=$1",
        &[&active.user_id, &hash],
    )?;
    revoke(&mut tx, active.user_id)?;
    audit(
        &mut tx,
        Some(active.user_id),
        active.user_id,
        "user_password_changed",
        serde_json::json!({"password_rotated": true}),
    )?;
    tx.commit()?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires an empty PostgreSQL database via VMOTTER_DATABASE_URL"]
    fn personal_ownership_is_automatic_private_and_stable() -> Result<()> {
        crate::storage::initialize()?;
        let mut db = crate::storage::connect()?;
        let admin = installation_admin(&mut db)?;
        let password = Uuid::new_v4().to_string();
        let add = |name: &str, role| create(Create {
            username: name.to_owned(), password: password.clone(), installation_role: role,
        }, Some(admin));
        let a = add("owner.a", None).unwrap();
        let b = add("owner.b", None).unwrap();
        let staff = add("staff", Some(InstallationRole::Admin)).unwrap();
        assert!(matches!(add("owner.a", None), Err(Failure::Conflict)));
        assert_eq!(staff.installation_role.as_deref(), Some("admin"));
        assert!(serde_json::to_value(&a)?.get("memberships").is_none());
        let log_in = |db: &mut postgres::Client, name: &str, management| -> Result<Login> {
            let mut tx = db.transaction()?;
            let result = login(&mut tx, name, &password, management)?;
            tx.commit()?;
            Ok(result)
        };
        assert!(matches!(log_in(&mut db, "staff", false)?, Login::Rejected));
        assert!(matches!(log_in(&mut db, "staff", true)?, Login::Managed(_)));
        assert!(matches!(log_in(&mut db, "owner.a", true)?, Login::Rejected));
        let Login::Managed(cookie) = log_in(&mut db, "owner.a", false)? else { panic!("login") };
        let key = auth::session_hash(cookie);
        let profile = serde_json::to_value(current(&key)?.unwrap())?;
        assert_eq!(profile["user_id"], a.id.to_string());
        assert!(profile.get("project").is_none() && profile.get("projects").is_none());
        let scope = session(&mut db, &key)?.unwrap().storage_key.unwrap();
        assert_eq!(scope, format!("u-{}", a.id.simple()));
        let other = format!("u-{}", b.id.simple());
        assert_ne!(scope, other);
        // Old grants may survive upgrades. Neither a foreign personal key nor
        // the installation administrator's key can become this user's scope.
        db.execute(
            "INSERT INTO vmotter.account_permissions VALUES
                ('default',$1,'operator'),($2,$1,'operator')",
            &[&a.id, &other],
        )?;
        let visible = db.query("SELECT project_id FROM vmotter.account_access WHERE user_id=$1", &[&a.id])?;
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].get::<_, String>(0), scope);
        assert_eq!(session(&mut db, &key)?.unwrap().storage_key, Some(scope.clone()));
        db.execute("UPDATE vmotter.account_sessions SET management=true WHERE user_id=$1", &[&a.id])?;
        assert!(current(&key)?.is_none());
        let Login::Managed(new_cookie) = log_in(&mut db, "owner.a", false)? else { panic!("login") };
        assert_eq!(session(&mut db, &auth::session_hash(new_cookie))?.unwrap().storage_key, Some(scope.clone()));
        db.execute("DELETE FROM vmotter.account_permissions WHERE project_id=$1 AND user_id=$2", &[&scope,&a.id])?;
        assert!(matches!(log_in(&mut db, "owner.a", false)?, Login::Rejected));
        assert_eq!(installation_admin(&mut db)?, admin);
        Ok(())
    }
}
