use serial2::SerialPort;
use std::fs::OpenOptions;
use std::io::ErrorKind;
use std::os::fd::AsRawFd;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

const QUESTION: &str = "Type yes";
const WITHOUT_STANDARD_INPUT: &str = "exec \"$@\" </dev/null";

pub struct Seen {
    pub output: Output,
    pub screen: String,
}

fn in_a_new_session(options: &[&str], command: &Command) -> Command {
    let mut session = Command::new("setsid");
    session.args(options).arg("--wait").args(["sh", "-c", WITHOUT_STANDARD_INPUT, "sh"]);
    session.arg(command.get_program()).args(command.get_args());
    if let Some(dir) = command.get_current_dir() {
        session.current_dir(dir);
    }
    for (name, value) in command.get_envs() {
        match value {
            Some(value) => session.env(name, value),
            None => session.env_remove(name),
        };
    }
    session
}

pub fn without_a_terminal(command: &Command) -> Output {
    in_a_new_session(&[], command).stdin(Stdio::null()).output().unwrap()
}

pub fn person_answers(command: &Command, answer: impl FnOnce(&str) -> &'static str) -> Seen {
    let (mut person, theirs) = SerialPort::pair().unwrap();
    person.set_read_timeout(Duration::from_millis(50)).unwrap();
    let name = std::fs::read_link(format!("/proc/self/fd/{}", theirs.as_raw_fd())).unwrap();
    let terminal = OpenOptions::new().read(true).write(true).open(name).unwrap();
    let child = in_a_new_session(&["--ctty"], command).stdin(terminal).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let finished = std::thread::spawn(move || child.wait_with_output().unwrap());
    let mut answer = Some(answer);
    let mut screen = Vec::new();
    let mut part = [0; 4096];
    loop {
        let done = finished.is_finished();
        match person.read(&mut part) {
            Ok(count) if count > 0 => screen.extend_from_slice(&part[..count]),
            Err(e) if e.kind() != ErrorKind::TimedOut => panic!("the terminal: {e}"),
            _ if done => break,
            _ => {}
        }
        let shown = String::from_utf8_lossy(&screen);
        if shown.contains(QUESTION) {
            if let Some(answer) = answer.take() {
                person.write_all(format!("{}\n", answer(&shown)).as_bytes()).unwrap();
            }
        }
    }
    drop(theirs);
    Seen { output: finished.join().unwrap(), screen: String::from_utf8(screen).unwrap() }
}

pub fn person_accepts(command: &Command) -> Output {
    person_answers(command, |_| "yes").output
}
