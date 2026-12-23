mod common;

use std::time::Duration;

use common::{connections, fixture, known, options, plant, start, TAGS};
use iron_runtime::Error;
use tokio::net::TcpListener;

fn refused(result: Result<iron_runtime::Site, Error>) -> String {
    match result {
        Err(Error::Refused(message)) => message,
        Err(other) => panic!("expected a refusal, got {other:?}"),
        Ok(_) => panic!("expected a refusal, but the site started"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn req_dep_004_durable_state_lives_in_the_data_directory() {
    let f = plant("data");
    let site = start(&f).await;
    known(site.address, "plant.level").await;
    assert_eq!(site.data_dir, f.data);
    assert_eq!(site.buffer, iron_runtime::BufferStore::Opened);
    site.shutdown().await.unwrap();
    assert!(f.data.join("historian.db").is_file());
    assert!(f.data.join("alarms.db").is_file());
    assert!(f.data.join("buffer.db").is_file(), "the edge buffer persists in the data directory");
    assert!(!f.project.join("historian.db").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&f.data), 0o700, "the data directory is its owner's only");
        for db in ["historian.db", "alarms.db", "buffer.db"] {
            assert_eq!(mode(&f.data.join(db)), 0o600, "{db} is its owner's only");
        }
    }
    let blocker = f.root.join("not-a-directory");
    std::fs::write(&blocker, "x").unwrap();
    let mut o = options(&f);
    o.data_dir = Some(blocker.join("data"));
    let message = refused(iron_runtime::start(o).await);
    assert!(message.contains("not-a-directory"), "the refusal names the directory: {message}");
}

#[tokio::test(flavor = "multi_thread")]
async fn req_dep_005_shutdown_stores_what_was_handed_over_and_closes_the_databases() {
    let f = plant("shutdown");
    let site = start(&f).await;
    let last = known(site.address, "plant.temperature").await["ts"].as_i64().unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    site.shutdown().await.unwrap();
    for db in ["historian.db", "alarms.db", "buffer.db"] {
        assert!(!f.data.join(format!("{db}-wal")).exists(), "{db} was closed cleanly: its write-ahead log was checkpointed away");
    }
    let reader = iron_historian::SqliteHistorian::open(
        &f.data.join("historian.db"),
        iron_domain::history::Retention::default(),
        iron_domain::history::InForce { default: iron_testkit::time::ms(120_000), tags: Default::default() },
    )
    .unwrap();
    use iron_historian::Storage;
    let tag = iron_domain::path::TagPath::parse("plant.temperature").unwrap();
    let stored = reader.raw(&tag, iron_testkit::time::at(last), iron_testkit::time::at(last + 60_000)).unwrap();
    assert!(stored.len() >= 3, "samples after the last one read were stored: {}", stored.len());
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cli_005_with_sim_no_device_connection_is_opened() {
    let device = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = device.local_addr().unwrap().port();
    for sim in [true, false] {
        let f = fixture("nodial", &[("config/tags/plant.yaml", TAGS), ("config/connections.yaml", &connections(port))]);
        let mut o = options(&f);
        o.sim = sim;
        let site = iron_runtime::start(o).await.unwrap();
        let dialed = tokio::time::timeout(Duration::from_secs(2), device.accept()).await.is_ok();
        if sim {
            known(site.address, "plant.temperature").await;
        }
        site.shutdown().await.unwrap();
        assert_eq!(dialed, !sim, "sim={sim}: a device connection was {}opened", if dialed { "" } else { "not " });
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cli_006_set_replaces_a_source_and_refuses_what_validate_would() {
    let f = plant("set");
    let mut o = options(&f);
    o.sets = vec!["plant.pump=cycle:200ms:true:false".to_string()];
    let site = iron_runtime::start(o).await.unwrap();
    let pump = known(site.address, "plant.pump").await;
    assert!(pump["value"].is_boolean(), "the simulated pump has a value: {pump}");
    site.shutdown().await.unwrap();
    let before = std::fs::read_to_string(f.project.join("config/tags/plant.yaml")).unwrap();
    assert_eq!(before, TAGS, "the project's files are not changed");
    for (sim, set, expect) in [
        (false, "plant.pump=cycle:1s:true:false", "needs --sim"),
        (true, "plant.doubled=sine:0:1:1s", "derived"),
        (true, "plant.nothing=sine:0:1:1s", "no tag"),
        (true, "plant.pump=sine:0:1:1s", "type"),
        (true, "plant.temperature=sine:5:1:1s", "less than"),
        (true, "plant.temperature=wobble:1", "unknown generator"),
        (true, "plant.temperature", "TAG=GENERATOR"),
    ] {
        let f = plant("set-refused");
        let mut o = options(&f);
        o.sim = sim;
        o.sets = vec![set.to_string()];
        let message = refused(iron_runtime::start(o).await);
        assert!(message.contains(expect), "{set}: {message}");
        assert!(!f.data.exists(), "{set}: nothing started");
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn req_dep_004_an_existing_data_directory_is_checked_never_changed() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let set = |p: &std::path::Path, m: u32| std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
    for (existing, starts, warns) in
        [(0o700, true, false), (0o755, true, true), (0o750, true, true), (0o775, false, false), (0o757, false, false)]
    {
        let f = plant("existing");
        std::fs::create_dir_all(&f.data).unwrap();
        std::fs::write(f.data.join("notes.txt"), "kept").unwrap();
        set(&f.data, existing);
        let started = iron_runtime::start(options(&f)).await;
        assert_eq!(mode(&f.data), existing, "{existing:o}: an existing directory's mode is never changed");
        match started {
            Ok(site) => {
                assert!(starts, "{existing:o} should have been refused");
                let warned = site.warnings.iter().any(|w| w.contains("readable by group or others"));
                assert_eq!(warned, warns, "{existing:o}: {:?}", site.warnings);
                site.shutdown().await.unwrap();
                assert_eq!(mode(&f.data.join("historian.db")), 0o600, "a database file the server creates is its owner's only");
            }
            Err(Error::Refused(message)) => {
                assert!(!starts, "{existing:o} should have started: {message}");
                assert!(message.contains("writable by group or others"), "{message}");
                assert!(!f.data.join("historian.db").exists(), "nothing was created in a refused directory");
            }
            Err(other) => panic!("{other:?}"),
        }
        assert_eq!(std::fs::read_to_string(f.data.join("notes.txt")).unwrap(), "kept");
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn req_dep_004_a_data_directory_owned_by_another_user_is_refused() {
    use std::os::unix::fs::MetadataExt;
    let f = plant("foreign");
    let mine = std::fs::metadata(f.root.path()).unwrap().uid();
    let foreign = std::path::Path::new("/");
    if std::fs::metadata(foreign).unwrap().uid() == mine {
        return;
    }
    let mut o = options(&f);
    o.data_dir = Some(foreign.to_path_buf());
    let message = refused(iron_runtime::start(o).await);
    assert!(message.contains("not owned by the user running iron"), "{message}");
}

#[tokio::test(flavor = "multi_thread")]
async fn req_drv_046_an_opc_ua_user_without_a_password_refuses_to_start_unless_simulated() {
    let connections = "plc_02:\n  host: 127.0.0.1\n  port: 9\n  security: Basic256Sha256\n  user: iron\n";
    let tags = "plant:\n  run: { source: \"opcua://plc_02/ns=2;s=Run\", type: bool }\n";
    let f = fixture("opcua-password", &[("config/tags/plant.yaml", tags), ("config/connections.yaml", connections)]);
    let mut o = options(&f);
    o.secret = |_| None;
    iron_runtime::start(o.clone()).await.unwrap().shutdown().await.unwrap();
    o.sim = false;
    let report = match iron_runtime::start(o.clone()).await {
        Err(e @ Error::Invalid(_)) => e.to_string(),
        Err(other) => panic!("expected a diagnostic, got {other:?}"),
        Ok(_) => panic!("started without the password"),
    };
    assert!(report.contains("IRON-E123") && report.contains("IRON_OPCUA_PASSWORD_PLC_02 is not set"), "{report}");
    o.secret = |name| (name == "IRON_OPCUA_PASSWORD_PLC_02").then(|| "correct horse".to_string());
    let site = iron_runtime::start(o).await.unwrap();
    assert!(f.data.join("opcua/client.der").is_file());
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_drv_073_an_mqtt_user_without_a_password_refuses_to_start_naming_its_variable() {
    let connections = "broker: { host: 127.0.0.1, port: 9, security: tls, user: iron }\n";
    let tags = "plant:\n  run: { source: \"mqtt://broker/run\", type: bool }\n";
    let f = fixture("mqtt-password", &[("config/tags/plant.yaml", tags), ("config/connections.yaml", connections)]);
    let mut o = options(&f);
    o.secret = |_| None;
    o.sim = false;
    let report = iron_runtime::start(o).await.err().expect("started without the password").to_string();
    assert!(report.contains("IRON-E123") && report.contains("IRON_MQTT_PASSWORD_BROKER is not set"), "{report}");
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cli_037_the_start_names_the_tags_nothing_simulates_and_how_to_give_them_a_value() {
    let silent = "a:\n  hot: { source: \"modbus://plc_01/holding/0\", type: float32, unit: K, range: [0, 50] }\n  on: { source: \"modbus://plc_01/coil/0\", type: bool, simulate: \"step:true:true:0s\" }\n";
    let f = fixture("unsimulated", &[("config/tags/a.yaml", silent)]);
    for (sets, warned) in [(vec![], true), (vec!["a.hot=sine:0:50:60s".to_string()], false)] {
        let mut o = options(&f);
        (o.sim, o.sets) = (true, sets);
        let site = iron_runtime::start(o).await.unwrap();
        let said = site.warnings.iter().filter(|w| w.contains("1 tag reads a device and has no `simulate:`")).count();
        assert_eq!(said, usize::from(warned), "{:?}", site.warnings);
        assert!(
            !warned || site.warnings.iter().any(|w| w.contains("iron edit set a.hot.simulate \"sine:0:50:60s\"")),
            "{:?}",
            site.warnings
        );
        site.shutdown().await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn req_drv_087_req_api_004_on_a_real_server_an_invented_value_is_never_good_and_the_start_names_it() {
    let tags = "a:\n  made_up: { source: \"sim://step:7:7:1s\", type: float64, range: [0, 50], scan_rate: 100ms }\n  twice: { derived: \"a.made_up * 2\", type: float64, range: [0, 100] }\n  real: { source: \"modbus://plc_01/holding/0\", type: float32, range: [0, 50] }\n";
    let f = fixture("invented", &[("config/tags/a.yaml", tags), ("config/connections.yaml", &connections(9))]);
    common::add_user(&f, "anna", iron_domain::auth::Role::Operator);
    for (sim, quality) in [(false, "UNCERTAIN"), (true, "GOOD")] {
        let mut o = options(&f);
        o.sim = sim;
        let site = iron_runtime::start(o).await.unwrap();
        let cookie = common::login(site.address, "anna").await;
        for (tag, value) in [("a.made_up", 7.0), ("a.twice", 14.0)] {
            let state = common::eventually(tag, || async {
                let current = common::get_as(site.address, &cookie, &format!("/api/v1/current?tag={tag}")).await.json();
                Some(current["tags"][tag].clone()).filter(|state| !state["value"].is_null())
            })
            .await;
            assert_eq!((state["value"].as_f64(), state["quality"].as_str()), (Some(value), Some(quality)), "{tag} sim={sim}");
        }
        let named = site.warnings.iter().filter(|w| w.contains("1 tag reads no device") && w.contains("a.made_up")).count();
        assert_eq!(named, usize::from(!sim), "{:?}", site.warnings);
        let listed = common::get_as(site.address, &cookie, "/api/v1/tags").await.json();
        assert_eq!(listed["simulation"], sim, "only a server started with --sim is a simulation");
        let simulated: Vec<_> =
            listed["tags"].as_array().unwrap().iter().filter(|t| t["simulated"] == true).map(|t| t["path"].clone()).collect();
        assert_eq!(simulated, vec!["a.made_up"]);
        site.shutdown().await.unwrap();
    }
}
