use serial2::SerialPort;
use std::fs::OpenOptions;
use std::io::ErrorKind;
use std::os::fd::AsRawFd;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

const QUESTION: &str = "anything else to leave it: ";
const READY: &str = "ready";
const WITHOUT_STANDARD_INPUT: &str = "exec \"$@\" </dev/null";
const AT_A_PLAIN_TERMINAL: &str = "stty sane -echo -onlcr; printf ready >/dev/tty; read -r _; exec \"$@\" </dev/null";

pub struct Seen {
    pub output: Output,
    pub screen: String,
}

fn in_a_new_session(options: &[&str], script: &str, command: &Command) -> Command {
    let mut session = Command::new("setsid");
    session.args(options).arg("--wait").args(["sh", "-c", script, "sh"]);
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
    in_a_new_session(&[], WITHOUT_STANDARD_INPUT, command).stdin(Stdio::null()).output().unwrap()
}

pub fn number_shown(screen: &str) -> String {
    let (_, asked) = screen.rsplit_once("Type ").unwrap();
    asked.split_whitespace().next().unwrap().to_string()
}

pub fn person_types(command: &Command, before_the_question: &str, answer: impl FnOnce(&str) -> String) -> Seen {
    let (mut person, theirs) = SerialPort::pair().unwrap();
    person.set_read_timeout(Duration::from_millis(50)).unwrap();
    let name = std::fs::read_link(format!("/proc/self/fd/{}", theirs.as_raw_fd())).unwrap();
    let terminal = OpenOptions::new().read(true).write(true).open(name).unwrap();
    let mut session = in_a_new_session(&["--ctty"], AT_A_PLAIN_TERMINAL, command);
    session.env("TERM", "dumb").stdin(terminal);
    let script = session.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let finished = std::thread::spawn(move || script.wait_with_output().unwrap());
    let (mut typed_before, mut answer) = (Some(before_the_question), Some(answer));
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
        let shown = String::from_utf8_lossy(&screen).into_owned();
        if shown.starts_with(READY) {
            if let Some(text) = typed_before.take() {
                person.write_all(format!("\n{text}").as_bytes()).unwrap();
            }
        }
        if shown.contains(QUESTION) {
            if let Some(answer) = answer.take() {
                person.write_all(answer(&shown).as_bytes()).unwrap();
            }
        }
    }
    drop(theirs);
    let screen = String::from_utf8(screen).unwrap();
    Seen { output: finished.join().unwrap(), screen: screen.trim_start_matches(READY).to_string() }
}

pub fn person_answers(command: &Command, answer: impl FnOnce(&str) -> String) -> Seen {
    person_types(command, "", |screen| answer(screen) + "\n")
}

pub fn person_accepts(command: &Command) -> Output {
    person_answers(command, number_shown).output
}
