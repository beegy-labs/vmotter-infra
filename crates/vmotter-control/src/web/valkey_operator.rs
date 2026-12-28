//! Controller-local operator steps. The ordinary VM queue never executes a DBaaS reservation.
use super::*;
use serde_json::json;

pub fn valkey_operator(config: &FilePath, id: Uuid, receipt: Option<&FilePath>) -> Result<Value> {
    let mut cfg: Config = serde_json::from_slice(&std::fs::read(config)?)?;
    managed_network::validate(&mut cfg)?;
    let mut db = crate::storage::connect()?;
    let mut tx = db.transaction()?;
    let row = tx.query_one(
        "SELECT d.project_id,d.subnet_id,d.memory_gib,d.endpoint,d.state
        FROM vmotter.valkey_services d JOIN vmotter.project_members m ON m.project_id=d.project_id
        AND m.user_id=d.requested_by AND m.role='operator'
        JOIN vmotter.users u ON u.id=m.user_id AND u.enabled
        WHERE d.id=$1 AND d.access='private' AND d.mode='standalone'
        AND d.state IN ('requested','provisioning') FOR UPDATE OF d",
        &[&id],
    )?;
    let project: String = row.get(0);
    let subnet: Uuid = row.get(1);
    let memory: i32 = row.get(2);
    let endpoint: String = row.get(3);
    let state: String = row.get(4);
    let net = cfg
        .managed_subnets
        .get(&subnet)
        .context("unmanaged subnet")?;
    ensure!(
        cfg.edge_dhcp_subnets.contains(&subnet),
        "missing private DNS"
    );
    let worker = cfg.workers.get(&net.worker).context("missing worker")?;
    let image = "ubuntu-26.04";
    let path = worker.images.get(image).context("missing base image")?;
    if state == "requested" {
        ensure!(receipt.is_none(), "reserve before binding");
        let size = VmSize {
            vcpus: 2,
            memory_mib: memory as u32 * 2048 + 1024,
            root_disk_gib: 24,
            data_disk_gib: 8,
        };
        let request = Uuid::new_v4();
        let job = jobs::queue_sized_in(
            &mut tx,
            request,
            Some(&net.worker),
            &format!("vk-{}", id.simple()),
            image,
            size,
            jobs::LaunchOptions {
                project_id: Some(project.clone()),
                internal_only: true,
                unique_worker_name: true,
                ..Default::default()
            },
        )?;
        managed_network::attach_port(
            &mut tx,
            &job,
            subnet,
            request,
            &net.worker,
            &cfg.reserved_networks,
        )
        .map_err(|(_, msg)| anyhow::anyhow!(msg))?;
        ensure!(tx.execute("UPDATE vmotter.jobs SET valkey_service_id=$1,status='running',last_started_at=now(),creation_attempts=1
            WHERE id=$2 AND status='queued' AND valkey_service_id IS NULL",&[&id,&job.id])?==1,"job already claimed");
        tx.execute(
            "UPDATE vmotter.valkey_services SET state='provisioning' WHERE id=$1",
            &[&id],
        )?;
    }
    let row=tx.query_one("SELECT j.id,j.worker_name,p.id,p.mac::text,host(p.address),h.id,j.status,j.vcpus,j.memory_mib,j.root_disk_gib,j.data_disk_gib
        FROM vmotter.jobs j JOIN vmotter.network_ports p ON j.network_port_id=p.id
        JOIN vmotter.subnets s ON s.id=p.subnet_id JOIN vmotter.vpcs v ON v.id=s.vpc_id AND v.project_id=j.project_id
        JOIN vmotter.fleet_sites site ON site.zone_id=s.zone_id JOIN vmotter.fleet_hosts h ON h.site_id=site.id AND h.worker_name=j.host
        WHERE j.valkey_service_id=$1 AND j.internal_only AND j.project_id=$2 AND j.host=$3 AND p.subnet_id=$4
        AND j.image=$5 AND j.deletion_state IS NULL AND p.released_at IS NULL AND p.withdrawn_at IS NULL AND NOT s.external_dhcp
        AND NOT j.ssh_tls_enabled AND j.public_hostname IS NULL AND j.managed_vks_worker_id IS NULL FOR UPDATE OF j,p",
        &[&id,&project,&net.worker,&subnet,&image])?;
    let job: Uuid = row.get(0);
    let name: String = row.get(1);
    let port: Uuid = row.get(2);
    let mac: String = row.get(3);
    let address: String = row.get(4);
    let host: Uuid = row.get(5);
    let tap = managed_network::tap(port);
    let status: String = row.get(6);
    if let Some(file) = receipt {
        ensure!(status == "running", "already bound");
        let mut result: Value = serde_json::from_slice(&std::fs::read(file)?)?;
        let vm = Uuid::parse_str(result["id"].as_str().context("missing VM id")?)?;
        ensure!(
            !vm.is_nil()
                && result["private_mac"] == mac
                && result["name"] == format!("vmotter-{name}")
                && result["lan_mac"].is_null()
                && result["management_mac"].is_null()
                && result["ssh_host_key"].is_null(),
            "worker receipt does not match the reserved VM"
        );
        result["managed_address"] = json!(address);
        tx.execute("INSERT INTO vmotter.network_port_bindings(port_id,host_id,vm_id,bridge,tap) VALUES($1,$2,$3,$4,$5)",
            &[&port,&host,&vm,&net.bridge,&tap])?;
        tx.execute("UPDATE vmotter.jobs SET status='succeeded',result=$2,last_finished_at=now() WHERE id=$1",&[&job,&result])?;
        tx.execute("INSERT INTO vmotter.valkey_members(service_id,ordinal,job_id,port_id,vm_id) VALUES($1,1,$2,$3,$4)",&[&id,&job,&port,&vm])?;
    }
    tx.commit()?;
    Ok(
        json!({"plan":{"id":id,"access":"private","mode":"standalone","shards":1,"replicas":0,"memory_gib":memory,
        "endpoint":endpoint,"state":"provisioning"},"assignments":[address],"host":net.worker,"name":name,"mac":mac,"tap":tap,
        "image":path,"storage":worker.storage,"bridge":net.bridge,"vcpus":row.get::<_,i32>(7),"memory":row.get::<_,i32>(8),
        "root":row.get::<_,i32>(9),"data":row.get::<_,i32>(10),"job":job,"port":port}),
    )
}
