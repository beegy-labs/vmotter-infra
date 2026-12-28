use super::*;
use axum::Extension;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::json;
use sha2::{Digest, Sha256};

type Scope = Extension<auth::ProjectScope>;
type User = Extension<auth::Principal>;
type Tx<'a> = postgres::Transaction<'a>;
const DENIED: ApiError = (StatusCode::FORBIDDEN, "Registry access denied.");
const INVALID: ApiError = (StatusCode::BAD_REQUEST, "Invalid repository or member.");

async fn run(
    scope: Scope,
    user: User,
    write: bool,
    f: impl FnOnce(&mut Tx<'_>, &str, Uuid, bool) -> Result<Value, ApiError> + Send + 'static,
) -> Result<Json<Value>, ApiError> {
    task::spawn_blocking(move||{
 let project=scope.0.0;
 let actor=user.0.0;
 let mut db=crate::storage::connect().map_err(internal)?;
 let mut tx=db.transaction().map_err(internal)?;
 let op:bool=tx.query_opt("SELECT m.role='operator' FROM vmotter.account_access m JOIN vmotter.users u ON u.id=m.user_id WHERE m.project_id=$1 AND m.user_id=$2 AND u.enabled FOR SHARE OF m,u",&[&project,&actor]).map_err(internal)?.ok_or(DENIED)?.get(0);
 if write && !op{return Err(DENIED)}
 let out=f(&mut tx,&project,actor,op)?;
 tx.commit().map_err(internal)?;
 Ok(Json(out))
 }).await.map_err(internal)?
}

pub(super) async fn list(scope: Scope, user: User) -> Result<Json<Value>, ApiError> {
    run(scope,user,false,|tx,p,a,op|{
 let host=env::var("VMOTTER_REGISTRY_HOST").ok().filter(|h|vmotter_edge::valid_hostname(h));
 let rows=tx.query("SELECT jsonb_build_object('id',r.id,'name',r.name,'path','r'||replace(r.id::text,'-','')||'/'||r.name,
 'pull',g.user_id IS NOT NULL,'push',coalesce(g.can_push AND $3,false),
 'grants',(SELECT jsonb_agg(jsonb_build_object('username',u.username,'push',x.can_push) ORDER BY u.username) FROM vmotter.registry_grants x JOIN vmotter.users u ON u.id=x.user_id WHERE $3 AND x.repository=r.id),
 'tokens',(SELECT jsonb_agg(jsonb_build_object('id',t.id,'expires',t.expires_at,'push',t.can_push) ORDER BY t.expires_at) FROM vmotter.registry_tokens t WHERE t.repository=r.id AND t.user_id=$2 AND t.expires_at>now()))
 FROM vmotter.registry_repositories r LEFT JOIN vmotter.registry_grants g ON g.repository=r.id AND g.user_id=$2 WHERE r.project_id=$1 AND ($3 OR g.user_id IS NOT NULL) ORDER BY r.name",&[&p,&a,&op]).map_err(internal)?;
 Ok(json!({"host":host,"operator":op,"repositories":rows.iter().map(|r|r.get::<_,Value>(0)).collect::<Vec<_>>()}))
 }).await
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Change {
    Create {
        name: String,
    },
    Grant {
        repository: Uuid,
        username: String,
        access: Access,
    },
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Access {
    Pull,
    Push,
    Remove,
}

pub(super) async fn update(
    scope: Scope,
    user: User,
    Json(change): Json<Change>,
) -> Result<Json<Value>, ApiError> {
    run(scope,user,true,move|tx,p,_,_|{
 match change{
 Change::Create{name}=>{
 if name.len()>63 || !name.starts_with(|c:char| c.is_ascii_lowercase()) || name.split('-').any(|s|s.is_empty()|| !s.bytes().all(|c|c.is_ascii_lowercase()||c.is_ascii_digit())){return Err(INVALID)}
 tx.execute("INSERT INTO vmotter.registry_repositories(project_id,name) VALUES ($1,$2) ON CONFLICT DO NOTHING",&[&p,&name]).map_err(internal)?;
 }
 Change::Grant{repository,username,access}=>{
 let push=matches!(access,Access::Push);
 let row=tx.query_opt("SELECT m.user_id FROM vmotter.account_access m JOIN vmotter.users u ON u.id=m.user_id JOIN vmotter.registry_repositories r ON r.project_id=m.project_id WHERE r.project_id=$1 AND r.id=$2 AND u.username=$3 AND ($4 OR (u.enabled AND (NOT $5 OR m.role='operator'))) FOR UPDATE OF r FOR SHARE OF m,u",&[&p,&repository,&username,&matches!(access,Access::Remove),&push]).map_err(internal)?.ok_or(INVALID)?;
 let id:Uuid=row.get(0);
 tx.execute("DELETE FROM vmotter.registry_grants WHERE repository=$1 AND user_id=$2 AND ($3 OR can_push<>$4)",&[&repository,&id,&matches!(access,Access::Remove),&push]).map_err(internal)?;
 if !matches!(access,Access::Remove){
 tx.execute("INSERT INTO vmotter.registry_grants VALUES($1,$2,$3,$4) ON CONFLICT DO NOTHING",&[&p,&repository,&id,&push]).map_err(internal)?;
 }
 }}
 Ok(json!({"ok":true}))
 }).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Credential {
    repository: Uuid,
    push: bool,
}
pub(super) async fn issue(
    scope: Scope,
    user: User,
    Json(c): Json<Credential>,
) -> Result<Json<Value>, ApiError> {
    run(scope,user,c.push,move|tx,p,a,_|{
 let token=format!("{}{}",Uuid::new_v4().simple(),Uuid::new_v4().simple());
 let digest=Sha256::digest(token.as_bytes()).to_vec();
 let row=tx.query_opt("INSERT INTO vmotter.registry_tokens(repository,user_id,user_version,can_push,digest)
 SELECT g.repository,g.user_id,u.version,$4,$5 FROM vmotter.registry_grants g JOIN vmotter.users u ON u.id=g.user_id
 WHERE g.project_id=$1 AND g.repository=$2 AND g.user_id=$3 AND (NOT $4 OR g.can_push) FOR SHARE OF g RETURNING id",&[&p,&c.repository,&a,&c.push,&digest]).map_err(internal)?.ok_or(DENIED)?;
 Ok(json!({"username":row.get::<_,Uuid>(0),"token":token}))
 }).await
}
#[derive(Deserialize)]
pub(super) struct Revoke {
    id: Uuid,
}
pub(super) async fn revoke(
    scope: Scope,
    user: User,
    Json(c): Json<Revoke>,
) -> Result<Json<Value>, ApiError> {
    run(scope,user,false,move|tx,p,a,_|{
 tx.execute("DELETE FROM vmotter.registry_tokens t USING vmotter.registry_repositories r WHERE t.repository=r.id AND r.project_id=$1 AND t.user_id=$2 AND t.id=$3",&[&p,&a,&c.id]).map_err(internal)?;
 Ok(json!({"ok":true}))
 }).await
}

// nginx passes the original, unnormalized request target. Never allow cross-repository mounts.
fn target(method: &str, uri: &str) -> Option<(String, bool)> {
    let (path, q) = uri.split_once('?').unwrap_or((uri, ""));
    if q.split('&').any(|s| {
        !matches!(
            s.split('=').next(),
            Some("" | "digest" | "_state" | "n" | "last" | "artifactType")
        )
    }) {
        return None;
    }
    let read = matches!(method, "GET" | "HEAD");
    if read && path == "/v2/" {
        return Some((String::new(), false));
    }
    let mut parts = path.strip_prefix("/v2/")?.splitn(3, '/');
    let prefix = parts.next()?;
    let name = parts.next()?;
    let rest = parts.next()?;
    if rest.split('/').any(|s| matches!(s, "." | ".."))
        || !rest
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"/._:-".contains(&c))
    {
        return None;
    }
    let allowed = match method {
        "GET" | "HEAD" => {
            rest == "tags/list"
                || rest.starts_with("manifests/")
                || rest.starts_with("blobs/")
                || rest.starts_with("referrers/")
        }
        "POST" => rest == "blobs/uploads/",
        "PATCH" => rest.starts_with("blobs/uploads/"),
        "PUT" => rest.starts_with("blobs/uploads/") || rest.starts_with("manifests/"),
        _ => false,
    };
    allowed.then(|| (format!("{prefix}/{name}"), !read))
}

fn allowed(
    db: &mut impl postgres::GenericClient,
    id: Uuid,
    password: &str,
    path: &str,
    push: bool,
) -> Result<bool> {
    let hash = Sha256::digest(password.as_bytes()).to_vec();
    Ok(db.query_opt("SELECT 1 FROM vmotter.registry_tokens t
 JOIN vmotter.registry_grants g USING(repository,user_id)
 JOIN vmotter.account_access m USING(project_id,user_id)
 JOIN vmotter.users u ON u.id=t.user_id
 JOIN vmotter.registry_repositories r ON r.id=t.repository
 WHERE t.id=$1 AND t.digest=$2 AND t.expires_at>now() AND u.enabled AND u.version=t.user_version
 AND ($3='' OR $3='r'||replace(r.id::text,'-','')||'/'||r.name)
 AND (NOT $4 OR (m.role='operator' AND t.can_push AND g.can_push))",&[&id,&hash,&path,&push])?.is_some())
}
pub(super) async fn check(h: HeaderMap) -> axum::response::Response {
    let get = |name: &str| h.get(name).and_then(|v| v.to_str().ok()).unwrap_or("");
    use subtle::ConstantTimeEq;
    let Ok(key) = env::var("VMOTTER_REGISTRY_GATEWAY_KEY") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if key.len() < 32 || !bool::from(key.as_bytes().ct_eq(get("x-vcr-gateway").as_bytes())) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let unauthorized = || {
        (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Basic realm=\"VMOtter Registry\"")],
        )
            .into_response()
    };
    let Some((path, push)) = target(get("x-vcr-method"), get("x-vcr-uri")) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let Some(pair) = get("authorization")
        .strip_prefix("Basic ")
        .and_then(|s| STANDARD.decode(s).ok())
        .and_then(|b| String::from_utf8(b).ok())
    else {
        return unauthorized();
    };
    let Some((id, password)) = pair
        .split_once(':')
        .and_then(|(i, p)| Some((Uuid::parse_str(i).ok()?, p.to_owned())))
    else {
        return unauthorized();
    };
    if password.len() != 64 {
        return unauthorized();
    }
    match task::spawn_blocking(move || {
        allowed(&mut crate::storage::connect()?, id, &password, &path, push)
    })
    .await
    {
        Ok(Ok(true)) => StatusCode::NO_CONTENT.into_response(),
        Ok(Ok(false)) => unauthorized(),
        _ => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scopes() {
        for (m, p) in [
            ("DELETE", "/v2/r/a/manifests/latest"),
            ("POST", "/v2/r/a/blobs/uploads/?mount=x&from=r/b"),
            ("GET", "/v2/_catalog"),
            ("GET", "/v2/r/a/manifests/../b"),
            ("GET", "/v2/r/a/blobs/%2e%2e"),
        ] {
            assert!(target(m, p).is_none())
        }
        assert_eq!(
            target("GET", "/v2/r/a/manifests/latest"),
            Some(("r/a".into(), false))
        );
        assert_eq!(
            target("PATCH", "/v2/r/a/blobs/uploads/id?_state=x"),
            Some(("r/a".into(), true))
        );
    }

    #[tokio::test]
    #[ignore = "isolated PostgreSQL only"]
    async fn permissions() -> Result<()> {
        task::spawn_blocking(|| -> Result<()> {
            crate::storage::initialize()?;
            crate::storage::initialize()?;
            Ok(())
        })
        .await??;
        let db=task::spawn_blocking(||->Result<_>{
 let mut db=crate::storage::connect()?;
 let id:Uuid=db.query_one("INSERT INTO vmotter.users(username,password_hash) VALUES ('vcr-test','unused') RETURNING id",&[])?.get(0);
 db.execute("INSERT INTO vmotter.account_permissions VALUES ('default',$1,'operator')",&[&id])?;
 Ok(id)
 }).await??;
        let scope = || Extension(auth::ProjectScope("default".to_owned()));
        let actor = || Extension(auth::Principal(db));
        let _ = update(
            scope(),
            actor(),
            Json(Change::Create {
                name: "private".into(),
            }),
        )
        .await
        .unwrap();
        let row = list(scope(), actor()).await.unwrap();
        let repo = Uuid::parse_str(row.0["repositories"][0]["id"].as_str().unwrap())?;
        let cred = |push| {
            Json(Credential {
                repository: repo,
                push,
            })
        };
        assert!(issue(scope(), actor(), cred(false)).await.is_err());
        let grant = |access| {
            Json(Change::Grant {
                repository: repo,
                username: "vcr-test".into(),
                access,
            })
        };
        let _ = update(scope(), actor(), grant(Access::Pull)).await.unwrap();
        assert!(issue(scope(), actor(), cred(true)).await.is_err());
        let pull = issue(scope(), actor(), cred(false)).await.unwrap().0;
        let verify = |c: Value, read: bool, write: bool| {
            task::spawn_blocking(move || -> Result<()> {
                let mut conn = crate::storage::connect()?;
                let id = Uuid::parse_str(c["username"].as_str().unwrap())?;
                let pw = c["token"].as_str().unwrap();
                let path = format!("r{}/private", repo.simple());
                assert_eq!(allowed(&mut conn, id, pw, &path, false)?, read);
                assert_eq!(allowed(&mut conn, id, pw, &path, true)?, write);
                assert!(!allowed(&mut conn, id, pw, "r000/private", false)?);
                assert!(!allowed(&mut conn, id, "invalid", &path, false)?);
                Ok(())
            })
        };
        verify(pull.clone(), true, false).await??;
        let _ = update(scope(), actor(), grant(Access::Push)).await.unwrap();
        verify(pull, false, false).await??;
        let push = issue(scope(), actor(), cred(true)).await.unwrap().0;
        verify(push.clone(), true, true).await??;
        let _ = revoke(
            scope(),
            actor(),
            Json(Revoke {
                id: Uuid::parse_str(push["username"].as_str().unwrap())?,
            }),
        )
        .await
        .unwrap();
        verify(push, false, false).await??;
        let other = issue(scope(), actor(), cred(true)).await.unwrap().0;
        task::spawn_blocking(move || -> Result<()> {
            crate::storage::connect()?.execute(
                "UPDATE vmotter.account_permissions SET role='viewer' WHERE user_id=$1",
                &[&db],
            )?;
            Ok(())
        })
        .await??;
        verify(other.clone(), true, false).await??;
        assert!(update(scope(), actor(), grant(Access::Push)).await.is_err());
        task::spawn_blocking(move || -> Result<()> {
            crate::storage::connect()?.execute(
                "DELETE FROM vmotter.account_permissions WHERE user_id=$1",
                &[&db],
            )?;
            Ok(())
        })
        .await??;
        verify(other, false, false).await??;
        Ok(())
    }
}
