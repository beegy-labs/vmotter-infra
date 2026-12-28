use super::*;
use axum::Extension;
use serde_json::json;

#[derive(Deserialize, Serialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct RequestSpec {
    request_id: Uuid,
    subnet_id: Uuid,
    name: String,
    mode: String,
    memory_gib: i32,
    shards: i32,
    replicas: i32,
    #[serde(default = "private")]
    access: String,
    allowed_cidr: Option<String>,
}

fn private() -> String {
    "private".into()
}

impl RequestSpec {
    fn valid(&self) -> bool {
        !self.request_id.is_nil()
            && !self.subnet_id.is_nil()
            && (2..=48).contains(&self.name.len())
            && self.name.as_bytes()[0].is_ascii_lowercase()
            && !self.name.contains('.')
            && vmotter_edge::valid_hostname(&self.name)
            && matches!(self.memory_gib, 1 | 2 | 4)
            && match (&*self.access, self.allowed_cidr.as_deref()) {
                ("private", None) => true,
                ("public", Some(cidr)) => valid_cidr(cidr),
                _ => false,
            }
            && match self.mode.as_str() {
                "standalone" => self.shards == 1 && self.replicas == 0,
                "cluster" => (3..=16).contains(&self.shards) && (1..=2).contains(&self.replicas),
                _ => false,
            }
    }
}

fn endpoint(id: Uuid, region: &str, access: &str, suffix: &str) -> Result<String, ApiError> {
    let label = format!("vk-{}", id.simple());
    let suffix = suffix.to_ascii_lowercase();
    let host = match access {
        "private" => crate::dns::private_name(&label, Some(region), &suffix),
        "public" => crate::dns::public_name(&label, Some(region), &suffix),
        _ => return Err((StatusCode::BAD_REQUEST, "Invalid access mode.")),
    };
    if !crate::dns::valid_region(region) || host.len() > 249 || !vmotter_edge::valid_hostname(&host)
    {
        return Err((StatusCode::CONFLICT, "Invalid regional DNS configuration."));
    }
    Ok(host)
}

fn member(
    tx: &mut postgres::Transaction<'_>,
    project: &str,
    actor: Uuid,
    write: bool,
) -> Result<(), ApiError> {
    let allowed = tx
        .query_opt(
            "SELECT m.role FROM vmotter.account_access m JOIN vmotter.users u ON u.id=m.user_id
         WHERE m.project_id=$1 AND m.user_id=$2 AND u.enabled AND (NOT $3 OR m.role='operator')
         FOR SHARE OF m,u",
            &[&project, &actor, &write],
        )
        .map_err(internal)?;
    allowed
        .map(|_| ())
        .ok_or((StatusCode::FORBIDDEN, "Project membership required."))
}

pub(super) async fn list(
    Extension(auth::ProjectScope(project)): Extension<auth::ProjectScope>,
    Extension(auth::Principal(actor)): Extension<auth::Principal>,
) -> Result<Json<Value>, ApiError> {
    task::spawn_blocking(move || {
        let mut db = crate::storage::connect().map_err(internal)?;
        let mut tx = db.transaction().map_err(internal)?;
        member(&mut tx, &project, actor, false)?;
        let rows = tx
            .query(
                "SELECT jsonb_build_object('id',s.id,'name',name,'subnet_id',subnet_id,'mode',mode,
                 'access',access,'shards',shards,'replicas',replicas,'memory_gib',memory_gib,
                 'created_at',created_at,'allowed_cidr',allowed_cidr,
                 'domain',(SELECT to_jsonb(d)-'service_id' FROM vmotter.valkey_domains d WHERE d.service_id=s.id),
                 'public_route',(SELECT jsonb_build_object('hostname',r.hostname,'allowed',r.allowed::text)
                     FROM vmotter.valkey_public_routes r JOIN vmotter.valkey_vm_targets t ON t.id=r.service_id
                     JOIN vmotter.valkey_members m ON m.service_id=t.id AND m.vm_id=r.vm_id AND m.port_id=t.port_id
                     WHERE r.service_id=s.id AND r.enabled AND r.verified_at IS NOT NULL AND t.state='ready'),
                 'target',CASE WHEN access='public' THEN endpoint END,
                 'state',state,'endpoint',CASE WHEN state='ready' THEN endpoint END)
             FROM vmotter.valkey_services s
             WHERE project_id=$1 AND state <> 'retired' ORDER BY created_at DESC,id",
                &[&project],
            )
            .map_err(internal)?;
        tx.commit().map_err(internal)?;
        Ok(Json(Value::Array(
            rows.into_iter().map(|r| r.get(0)).collect(),
        )))
    })
    .await
    .map_err(internal)?
}

pub(super) async fn create(
    State(app): State<App>,
    Extension(auth::ProjectScope(project)): Extension<auth::ProjectScope>,
    Extension(auth::Principal(actor)): Extension<auth::Principal>,
    Json(spec): Json<RequestSpec>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    if !spec.valid() {
        return Err((StatusCode::BAD_REQUEST, "Invalid Valkey configuration."));
    }
    let Json(subnets) = super::managed_network::available(
        State(app.clone()),
        Extension(auth::ProjectScope(project.clone())),
    )
    .await?;
    if !subnets
        .iter()
        .any(|s| s.id == spec.subnet_id && s.valkey_eligible)
    {
        return Err((StatusCode::NOT_FOUND, "Managed subnet not found."));
    }
    task::spawn_blocking(move || {
        let suffix = if spec.access == "private" {
            app.config.dns.as_ref().map(|d| d.suffix.clone())
        } else {
            public_zone(&app.config).map_err(internal)?
        }
        .ok_or((StatusCode::CONFLICT, "DNS is not configured."))?;
        let mut db = crate::storage::connect().map_err(internal)?;
        let mut tx = db.transaction().map_err(internal)?;
        member(&mut tx, &project, actor, true)?;
        let result = reserve(&mut tx, &project, actor, &spec, &suffix)?;
        tx.commit().map_err(internal)?;
        Ok((StatusCode::ACCEPTED, Json(result)))
    })
    .await
    .map_err(internal)?
}

// Serialize requests per VPC. A replay may only recover the original, identical request.
fn reserve(
    tx: &mut postgres::Transaction<'_>,
    project: &str,
    actor: Uuid,
    spec: &RequestSpec,
    suffix: &str,
) -> Result<Value, ApiError> {
    let region: String = tx
        .query_opt(
            "SELECT r.name FROM vmotter.subnets s JOIN vmotter.vpcs v ON v.id=s.vpc_id
        JOIN vmotter.network_regions r ON r.id=v.region_id
        WHERE s.id=$1 AND v.project_id=$2 AND NOT s.external_dhcp FOR UPDATE OF v FOR SHARE OF s,r",
            &[&spec.subnet_id, &project],
        )
        .map_err(internal)?
        .ok_or((StatusCode::NOT_FOUND, "Managed subnet not found."))?
        .get(0);
    let id = Uuid::new_v4();
    let host = endpoint(id, &region, &spec.access, suffix)?;
    tx.execute("INSERT INTO vmotter.valkey_services(id,project_id,requested_by,request_id,subnet_id,name,mode,access,memory_gib,shards,replicas,endpoint,allowed_cidr)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13) ON CONFLICT DO NOTHING",
        &[&id,&project,&actor,&spec.request_id,&spec.subnet_id,&spec.name,&spec.mode,&spec.access,&spec.memory_gib,&spec.shards,&spec.replicas,&host,&spec.allowed_cidr]).map_err(internal)?;
    let row = tx
        .query_opt(
            "SELECT id,state FROM vmotter.valkey_services s
        WHERE project_id=$1 AND requested_by=$2 AND request_id=$3 AND to_jsonb(s) @> $4::jsonb",
            &[&project, &actor, &spec.request_id, &json!(spec)],
        )
        .map_err(internal)?
        .ok_or((
            StatusCode::CONFLICT,
            "Valkey name or request ID already used.",
        ))?;
    Ok(json!({"id":row.get::<_,Uuid>(0),"state":row.get::<_,String>(1)}))
}

fn valid_cidr(value: &str) -> bool {
    let Some((ip, bits)) = value.split_once('/') else {
        return false;
    };
    let (Ok(ip), Ok(bits)) = (ip.parse::<std::net::Ipv4Addr>(), bits.parse::<u32>()) else {
        return false;
    };
    (1..=32).contains(&bits) && u32::from(ip) & (u32::MAX >> (bits - 1) >> 1) == 0
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Action {
    Cancel { id: Uuid },
    Domain { id: Uuid, hostname: String },
    Verify { id: Uuid },
}

fn answer(host: &str, kind: &str, expected: &str) -> Result<bool, ApiError> {
    let result = std::process::Command::new("/usr/bin/dig")
        .args([
            "-r",
            "+time=2",
            "+tries=1",
            "+short",
            kind,
            &format!("{host}."),
        ])
        .output()
        .map_err(internal)?;
    if !result.status.success() {
        return Err((StatusCode::SERVICE_UNAVAILABLE, "DNS unavailable."));
    }
    Ok(String::from_utf8_lossy(&result.stdout)
        .lines()
        .next()
        .is_some_and(|line| {
            if kind == "CNAME" {
                line.trim_end_matches('.').eq_ignore_ascii_case(expected)
            } else {
                line == format!("\"{expected}\"")
            }
        }))
}

pub(super) async fn change(
    Extension(auth::ProjectScope(project)): Extension<auth::ProjectScope>,
    Extension(auth::Principal(actor)): Extension<auth::Principal>,
    Json(action): Json<Action>,
) -> Result<StatusCode, ApiError> {
    task::spawn_blocking(move ||{
        let mut db=crate::storage::connect().map_err(internal)?;
        let mut tx=db.transaction().map_err(internal)?;
        member(&mut tx,&project,actor,true)?;
        let id=match &action {Action::Cancel{id}|Action::Domain{id,..}|Action::Verify{id}=>*id};
        let conflict=(StatusCode::CONFLICT,"Valkey request unavailable.");
        if matches!(action,Action::Cancel{..}){
            if tx.execute("UPDATE vmotter.valkey_services SET state='retired' WHERE id=$1 AND project_id=$2
            AND state='requested' AND NOT EXISTS (SELECT FROM vmotter.valkey_members WHERE service_id=$1)",&[&id,&project]).map_err(internal)?!=1{return Err(conflict)}
            tx.execute("DELETE FROM vmotter.valkey_domains WHERE service_id=$1 AND status<>'active'",&[&id]).map_err(internal)?;
        }else{
            let endpoint:String=tx.query_opt("SELECT CASE WHEN access='public' THEN endpoint ELSE (SELECT hostname FROM vmotter.valkey_public_routes WHERE service_id=$1 AND enabled AND verified_at IS NOT NULL) END FROM vmotter.valkey_services WHERE id=$1 AND project_id=$2
              AND (access='public' OR EXISTS(SELECT FROM vmotter.valkey_public_routes WHERE service_id=$1 AND enabled AND verified_at IS NOT NULL)) AND state IN ('requested','provisioning','ready') FOR UPDATE",&[&id,&project]).map_err(internal)?.ok_or(conflict)?.get(0);
            if let Action::Domain{hostname,..}=action{
                let hostname=hostname.trim_end_matches('.').to_ascii_lowercase();
                if !vmotter_edge::valid_hostname(&hostname)||hostname.len()>244||!hostname.contains('.')||hostname.parse::<std::net::Ipv4Addr>().is_ok()||hostname==endpoint||hostname.ends_with(".vmotter.com")||hostname=="vmotter.com"{
                    return Err((StatusCode::BAD_REQUEST,"Invalid domain."))
                }
                if tx.execute("INSERT INTO vmotter.valkey_domains AS d(service_id,hostname,challenge,status) VALUES($1,$2,$3,'pending')
                ON CONFLICT(service_id) DO UPDATE SET hostname=$2,challenge=$3,status='pending',checked_at=NULL WHERE d.status IN ('pending','cname_error','txt_error')",
                &[&id,&hostname,&Uuid::new_v4()]).map_err(internal)?!=1{return Err(conflict)}
            }else{
                let row=tx.query_opt("SELECT hostname,challenge FROM vmotter.valkey_domains WHERE service_id=$1
                  AND status IN ('pending','cname_error','txt_error') AND (checked_at IS NULL OR checked_at<now()-interval '10 seconds')",&[&id]).map_err(internal)?.ok_or(conflict)?;
                let host:String=row.get(0);
                let token:Uuid=row.get(1);
                tx.execute("UPDATE vmotter.valkey_domains SET checked_at=now() WHERE service_id=$1",&[&id]).map_err(internal)?;
                tx.commit().map_err(internal)?;
                let state=if !answer(&host,"CNAME",&endpoint)?{"cname_error"}
                   else if !answer(&format!("_vmotter.{host}"),"TXT",&format!("vmotter-verify={token}"))?{"txt_error"}else{"verified"};
                tx=db.transaction().map_err(internal)?;
                member(&mut tx,&project,actor,true)?;
                if tx.execute("UPDATE vmotter.valkey_domains SET status=$3 WHERE service_id=$1 AND challenge=$2 AND status IN ('pending','cname_error','txt_error') AND EXISTS (SELECT FROM vmotter.valkey_services WHERE id=$1 AND project_id=$4 AND state<>'retired')",&[&id,&token,&state,&project]).map_err(|_|conflict)?!=1{return Err(conflict)}
            }
        }
        tx.commit().map_err(internal)?;
        Ok(StatusCode::NO_CONTENT)
    }).await.map_err(internal)?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_by_default_and_no_target_override() {
        let mut input = json!({"name":"cache","mode":"cluster","shards":3,"replicas":1,"memory_gib":2,
            "subnet_id":Uuid::new_v4(),"request_id":Uuid::new_v4()});
        let mut spec: RequestSpec = serde_json::from_value(input.clone()).unwrap();
        assert!(spec.valid());
        assert_eq!(spec.access, "private");
        assert!(
            endpoint(spec.request_id, "seoul", &spec.access, "example.test")
                .unwrap()
                .ends_with(".seoul.private.example.test")
        );
        input["cluster_id"] = json!(Uuid::new_v4());
        assert!(serde_json::from_value::<RequestSpec>(input).is_err());
        assert!(valid_cidr("203.0.113.0/24"));
        assert!(valid_cidr("203.0.113.9/32"));
        assert!(!valid_cidr("203.0.113.1/24"));
        assert!(!valid_cidr("0.0.0.0/0"));
        spec.shards = 2;
        assert!(!spec.valid());
        spec.mode = "standalone".into();
        assert!(!spec.valid());
        spec.shards = 1;
        spec.replicas = 0;
        assert!(spec.valid());
    }
}

#[test]
#[ignore = "requires an empty PostgreSQL database via VMOTTER_DATABASE_URL"]
fn valkey_project_and_replay() -> Result<()> {
    crate::storage::initialize()?;
    crate::storage::initialize()?;
    let mut db = crate::storage::connect()?;
    let mut tx = db.transaction()?;
    let subnet_id=tx.query_one(
        "WITH r AS (INSERT INTO vmotter.network_regions(name) VALUES ('seoul') RETURNING id),
         z AS (INSERT INTO vmotter.network_zones(region_id,name) SELECT id,'zone' FROM r RETURNING id,region_id),
         v AS (INSERT INTO vmotter.vpcs(project_id,region_id,name) SELECT 'default',id,'vpc' FROM r RETURNING id,region_id)
         INSERT INTO vmotter.subnets(vpc_id,zone_id,region_id,name,prefix)
         SELECT v.id,z.id,v.region_id,'subnet','172.30.2.0/24' FROM v JOIN z USING (region_id) RETURNING id",&[])?.get(0);
    let actor:Uuid=tx.query_one("INSERT INTO vmotter.users(username,password_hash) VALUES ('test-operator','unused') RETURNING id",&[])?.get(0);
    tx.execute(
        "INSERT INTO vmotter.account_permissions VALUES ('default',$1,'operator')",
        &[&actor],
    )?;
    assert!(member(&mut tx, "default", actor, true).is_ok());
    assert!(member(&mut tx, "other", actor, true).is_err());
    let mut spec = RequestSpec {
        request_id: Uuid::new_v4(),
        subnet_id,
        name: "orders".into(),
        mode: "cluster".into(),
        memory_gib: 2,
        shards: 3,
        replicas: 1,
        access: private(),
        allowed_cidr: None,
    };
    let first = reserve(&mut tx, "default", actor, &spec, "example.test").unwrap();
    assert_eq!(
        first,
        reserve(&mut tx, "default", actor, &spec, "example.test").unwrap()
    );
    assert_eq!(first["state"], "requested");
    let service_id: Uuid = serde_json::from_value(first["id"].clone())?;
    tx.execute(
        "UPDATE vmotter.valkey_services SET state='provisioning' WHERE id=$1",
        &[&service_id],
    )?;
    assert!(
        tx.query(
            "SELECT * FROM vmotter.valkey_bootstrap_plans WHERE id=$1",
            &[&service_id]
        )?
        .is_empty()
    );
    spec.shards = 4;
    assert_eq!(
        reserve(&mut tx, "default", actor, &spec, "example.test")
            .unwrap_err()
            .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        reserve(&mut tx, "other", actor, &spec, "example.test")
            .unwrap_err()
            .0,
        StatusCode::NOT_FOUND
    );
    tx.execute(
        "UPDATE vmotter.account_permissions SET role='viewer' WHERE user_id=$1",
        &[&actor],
    )?;
    assert!(member(&mut tx, "default", actor, true).is_err());
    assert!(member(&mut tx, "default", actor, false).is_ok());
    tx.rollback()?;
    Ok(())
}

#[test]
#[ignore = "requires an isolated, disposable PostgreSQL database"]
fn valkey_project_and_replay_domain_lifecycle() -> Result<()> {
    crate::storage::initialize()?;
    let mut db = crate::storage::connect()?;
    let mut tx = db.transaction()?;
    let subnet: Uuid = tx.query_one(
        "WITH r AS (INSERT INTO vmotter.network_regions(name) VALUES ('busan') RETURNING id),
         z AS (INSERT INTO vmotter.network_zones(region_id,name) SELECT id,'busan-a' FROM r RETURNING id,region_id),
         v AS (INSERT INTO vmotter.vpcs(project_id,region_id,name) SELECT 'default',id,'test-b' FROM r RETURNING id,region_id)
         INSERT INTO vmotter.subnets(vpc_id,zone_id,region_id,name,prefix)
         SELECT v.id,z.id,v.region_id,'test-b','172.30.3.0/24' FROM v JOIN z USING (region_id) RETURNING id",&[])?.get(0);
    let actor:Uuid=tx.query_one("INSERT INTO vmotter.users(username,password_hash) VALUES ('test-domain','unused') RETURNING id",&[])?.get(0);
    tx.execute(
        "INSERT INTO vmotter.account_permissions VALUES ('default',$1,'operator')",
        &[&actor],
    )?;
    let spec = RequestSpec {
        request_id: Uuid::new_v4(),
        subnet_id: subnet,
        name: "test-dns".into(),
        mode: "standalone".into(),
        memory_gib: 1,
        shards: 1,
        replicas: 0,
        access: "public".into(),
        allowed_cidr: Some("203.0.113.7/32".into()),
    };
    assert!(spec.valid());
    let item = reserve(&mut tx, "default", actor, &spec, "example.test").unwrap();
    let id: Uuid = serde_json::from_value(item["id"].clone())?;
    tx.commit()?;
    let scope = || Extension(auth::ProjectScope("default".into()));
    let principal = || Extension(auth::Principal(actor));
    tokio::runtime::Runtime::new()?.block_on(async {
        let domain = |name: &str| {
            Json(Action::Domain {
                id,
                hostname: name.into(),
            })
        };
        assert!(
            change(scope(), principal(), domain("evil.vmotter.com"))
                .await
                .is_err()
        );
        assert_eq!(
            change(scope(), principal(), domain("cache.example.org"))
                .await
                .unwrap(),
            StatusCode::NO_CONTENT
        );
        let items = list(scope(), principal()).await.unwrap().0;
        let service = items
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == json!(id))
            .unwrap();
        assert_eq!(service["domain"]["status"], "pending");
        assert_eq!(service["allowed_cidr"], "203.0.113.7/32");
        assert!(service["endpoint"].is_null());
        assert!(service["target"].is_string());
        assert!(
            change(
                Extension(auth::ProjectScope("elsewhere".into())),
                principal(),
                Json(Action::Cancel { id })
            )
            .await
            .is_err()
        );
        assert_eq!(
            change(scope(), principal(), Json(Action::Cancel { id }))
                .await
                .unwrap(),
            StatusCode::NO_CONTENT
        );
        assert!(
            list(scope(), principal())
                .await
                .unwrap()
                .0
                .as_array()
                .unwrap()
                .iter()
                .all(|s| s["id"] != json!(id))
        );
    });
    Ok(())
}
