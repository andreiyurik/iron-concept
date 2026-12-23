use iron_config::{Files, Project};
use iron_domain::path::{EdgeId, Segment};
use iron_domain::transport::Ownership;
use iron_drivers::Site;
use iron_edge::{Commands, EdgeConfig, Plan};
use iron_runtime::commands::{definitions, longest_window};
use iron_testkit::dir::TempDir;
use iron_testkit::repo;
use iron_transport::{in_process, Config, SystemClock};
use std::path::Path;
use std::sync::Arc;

const EDGE: Segment = Segment::new("edge_01");

fn start_without_letting_it_dial(project: &Project, dir: &Path) -> Result<(), String> {
    let edge = EdgeId::from(EDGE);
    let config = EdgeConfig::new(&edge, project.areas(), "hash");
    let plan = Plan::new(project, &config).map_err(|errors| format!("{errors:?}"))?;
    let commands = Commands::from_project(project, &config, false);
    let mut bus = Config::new("site", "hash", vec![Ownership { edge, areas: project.areas() }]);
    bus.longest_command_window = longest_window(&definitions(project));
    let clock = Arc::new(SystemClock);
    let bus = in_process(bus, clock.clone()).map_err(|e| format!("{e:?}"))?;
    let site = Site { data_dir: dir.to_path_buf(), secret: |_| Some("secret".to_string()) };
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let _inside = runtime.enter();
    iron_edge::start_commanding(plan, config, project, &commands, clock, |connection| connection.open(&site), bus.edges)
        .map(drop)
        .map_err(|e| e.to_string())
}

fn example_projects() -> Vec<(String, Files)> {
    let examples = std::fs::read_dir(repo::path("examples")).unwrap().map(|entry| entry.unwrap().path());
    let projects: Vec<_> = examples
        .filter(|path| path.join("config").is_dir())
        .map(|path| (path.display().to_string(), iron_config::load(&path).unwrap()))
        .collect();
    assert!(!projects.is_empty());
    for (name, files) in &projects {
        let report = iron_config::check(files).report;
        assert!(report.is_valid(), "{name}: {report:?}");
    }
    projects
}

#[test]
fn req_drv_034_083_to_086_whatever_validates_starts() {
    let dir = TempDir::new("valid-projects-start");
    let (mut connections, mut commands) = (0, 0);
    let mut refused = Vec::new();
    for (name, files) in repo::vector_projects().into_iter().chain(example_projects()) {
        let checked = iron_config::check(&files);
        if !checked.report.is_valid() {
            continue;
        }
        connections += checked.project.connections.len();
        commands += checked.project.commands.len();
        if let Err(reason) = start_without_letting_it_dial(&checked.project, dir.path()) {
            refused.push(format!("{name}: {reason}"));
        }
    }
    assert!(refused.is_empty(), "valid, but refused at start:\n{}", refused.join("\n"));
    assert!(connections >= 20 && commands >= 20, "only {connections} connections and {commands} commands started");
}
