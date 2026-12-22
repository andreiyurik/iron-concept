mod limits;
pub mod outline;
mod usage;

pub use limits::SOURCE_BYTES;

use iron_domain::time::Millis;
use iron_domain::{TagType, Value};
use ironplc_codegen::EmptyLookup;
use ironplc_container::Container;
use ironplc_dsl::core::{FileId, SourceSpan};
use ironplc_dsl::diagnostic::Diagnostic;
use ironplc_parser::options::CompilerOptions;
use ironplc_parser::{parse_program, tokenize_program};
use ironplc_project::project::{MemoryBackedProject, Project};
use ironplc_vm::error::Trap;
use ironplc_vm::{Clock, Vm, VmBuffers, VmRunning};
use ironplc_vm_variables::{Value as StValue, ValueType, VarSection, Variable as StVariable, Variables};
use std::collections::BTreeMap;
use std::time::Duration;

pub const COMPILER: &str = "IronPLC 0.262.0";
const COMPILER_SOURCE_LINE: &str = ".rs#L";
const COMPILER_STACK_BYTES: usize = 256 << 20;
const JUMPS_AND_CALLS_PER_CYCLE: u64 = 1_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub code: Option<String>,
    pub file: String,
    pub start: usize,
    pub end: usize,
    pub message: String,
    pub help: String,
}

impl Problem {
    fn of_the_compiler(d: &Diagnostic) -> Problem {
        let label = said_about_the_program(&d.primary.message).map(|m| format!(": {}", without_flags(m))).unwrap_or_default();
        Problem {
            code: Some(d.code.clone()),
            file: d.primary.file_id.to_string(),
            start: d.primary.location.start,
            end: d.primary.location.end,
            message: format!("{}{label}", without_flags(&d.description())),
            help: without_flags(&d.help.join(" ")),
        }
    }
}

fn options() -> CompilerOptions {
    CompilerOptions {
        allow_c_style_comments: true,
        allow_empty_var_blocks: true,
        allow_missing_semicolon: true,
        allow_paren_string_length: true,
        allow_pragmas: true,
        ..CompilerOptions::default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    Source(Vec<Problem>),
    Programs(usize),
    NoCycleTime,
    CycleTime(Duration),
    CompilerStopped,
    NoMemory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Input,
    Output,
    Internal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    pub file: String,
    pub start: usize,
    pub end: usize,
}

impl Site {
    fn of(span: &SourceSpan) -> Site {
        Site { file: span.file_id.to_string(), start: span.start, end: span.end }
    }
}

#[derive(Debug, Clone)]
pub struct Variable {
    st: StVariable,
    assigned: Option<Site>,
    read: bool,
}

impl Variable {
    #[must_use]
    pub fn assigned(&self) -> Option<&Site> {
        self.assigned.as_ref()
    }

    #[must_use]
    pub fn is_read(&self) -> bool {
        self.read
    }

    #[must_use]
    pub fn name(&self) -> &str {
        self.st.name()
    }

    #[must_use]
    pub fn type_name(&self) -> &str {
        self.st.type_name()
    }

    #[must_use]
    pub fn role(&self) -> Role {
        match self.st.section() {
            Some(VarSection::Input) => Role::Input,
            Some(VarSection::Output) => Role::Output,
            _ => Role::Internal,
        }
    }

    #[must_use]
    pub fn carries(&self, ty: TagType) -> bool {
        self.st.value_type().is_some_and(|st| {
            matches!(
                (ty, st),
                (TagType::Bool, ValueType::Bool)
                    | (TagType::Int16, ValueType::Int)
                    | (TagType::Uint16, ValueType::Uint | ValueType::Word)
                    | (TagType::Int32, ValueType::Dint)
                    | (TagType::Uint32, ValueType::Udint | ValueType::Dword)
                    | (TagType::Float32, ValueType::Real)
                    | (TagType::Float64, ValueType::Lreal)
            )
        })
    }

    fn encode(&self, value: Value) -> StValue {
        match (value, self.st.value_type()) {
            (Value::Bool(b), _) => StValue::Bool(b),
            (Value::Number(n), Some(ValueType::Real | ValueType::Lreal)) => StValue::Real(n),
            (Value::Number(n), Some(ValueType::Word | ValueType::Dword)) => StValue::Bits(n.round() as u64),
            (Value::Number(n), _) => StValue::Int(n.round() as i128),
        }
    }
}

#[must_use]
pub fn st_type(ty: TagType) -> &'static str {
    match ty {
        TagType::Bool => "BOOL",
        TagType::Int16 => "INT",
        TagType::Uint16 => "UINT",
        TagType::Int32 => "DINT",
        TagType::Uint32 => "UDINT",
        TagType::Float32 => "REAL",
        TagType::Float64 => "LREAL",
    }
}

#[derive(Debug, Clone)]
pub struct Program {
    container: Container,
    variables: Vec<Variable>,
    cycle: Millis,
    unsimulated: BTreeMap<String, Site>,
}

pub struct Memory(VmBuffers);

pub struct Plc<'a>(VmRunning<'a>);

struct Unmeasured;

impl Clock for Unmeasured {
    fn now(&mut self) -> Duration {
        Duration::ZERO
    }
}

impl Program {
    pub fn compile(sources: &[(&str, &str)]) -> Result<Program, Refused> {
        let compiled = std::thread::scope(|scope| {
            let compiler = std::thread::Builder::new().stack_size(COMPILER_STACK_BYTES);
            let running = compiler.spawn_scoped(scope, || Program::compile_here(sources)).map_err(|_| Refused::NoMemory)?;
            running.join().map_err(|_| Refused::CompilerStopped)
        });
        compiled?
    }

    fn compile_here(sources: &[(&str, &str)]) -> Result<Program, Refused> {
        let options = options();
        let id = |file: &str| FileId::from_string(file);
        if let Some(problem) = limits::too_large(sources) {
            return Err(Refused::Source(vec![problem]));
        }
        let tokens: Vec<_> = sources.iter().map(|(file, text)| tokenize_program(text, &id(file), &options, 0, 0).0).collect();
        let unreadable = tokens.iter().filter_map(|tokens| limits::unreadable(tokens));
        let unreadable: Vec<Problem> = unreadable.chain(limits::too_long(&tokens)).collect();
        let unsimulated = limits::unsimulated(&tokens);
        drop(tokens);
        if !unreadable.is_empty() {
            return Err(Refused::Source(unreadable));
        }
        let parsed: Vec<_> = sources.iter().filter_map(|(file, text)| parse_program(text, &id(file), &options).ok()).collect();
        let refused = limits::refused_declarations(&parsed);
        if !refused.is_empty() {
            return Err(Refused::Source(refused));
        }
        let mut project = MemoryBackedProject::new(options);
        for (file, text) in sources {
            project.add_source(id(file), (*text).to_string());
        }
        let compiled = ironplc_project::compile(&mut project, &EmptyLookup, Vec::new());
        let Some(container) = compiled.container else {
            return Err(Refused::Source(compiled.diagnostics.iter().map(Problem::of_the_compiler).collect()));
        };
        let instances = container.task_table.programs.len();
        if instances != 1 {
            return Err(Refused::Programs(instances));
        }
        let task = container.task_table.programs[0].task_id;
        let interval = container.task_table.tasks.iter().find(|t| t.task_id == task).map_or(0, |t| t.interval_us);
        if interval == 0 {
            return Err(Refused::NoCycleTime);
        }
        let cycle = i64::try_from(interval / 1000).ok().filter(|ms| *ms > 0 && interval % 1000 == 0).map(Millis::from_ms);
        let cycle = cycle.ok_or(Refused::CycleTime(Duration::from_micros(interval)))?;
        let usage = project.analyzed_library().map(usage::of_the_program).unwrap_or_default();
        let used = |st: &StVariable| {
            let name = st.name().to_ascii_lowercase();
            Variable { st: st.clone(), assigned: usage.assigned.get(&name).map(Site::of), read: usage.read.contains(&name) }
        };
        let variables = Variables::new(&container).map(|v| v.iter().map(used).collect()).unwrap_or_default();
        Ok(Program { container, variables, cycle, unsimulated })
    }

    #[must_use]
    pub fn variables(&self) -> &[Variable] {
        &self.variables
    }

    #[must_use]
    pub fn unsimulated(&self) -> &BTreeMap<String, Site> {
        &self.unsimulated
    }

    #[must_use]
    pub fn cycle(&self) -> Millis {
        self.cycle
    }

    #[must_use]
    pub fn memory(&self) -> Memory {
        Memory(VmBuffers::from_container(&self.container))
    }

    pub fn start<'a>(&'a self, memory: &'a mut Memory) -> Result<Plc<'a>, String> {
        let mut ready = Vm::new().load(&self.container, &mut memory.0).map_err(|trap| explained(&trap))?;
        ready.set_fuel(Some(JUMPS_AND_CALLS_PER_CYCLE));
        ready.start().map(Plc).map_err(|fault| explained(&fault.trap))
    }
}

impl Plc<'_> {
    #[must_use]
    pub fn read(&self, variable: &Variable) -> Option<Value> {
        match variable.st.read(&self.0).ok()? {
            StValue::Bool(b) => Some(Value::Bool(b)),
            StValue::Int(n) => Some(Value::Number(n as f64)),
            StValue::Bits(n) => Some(Value::Number(n as f64)),
            StValue::Real(n) => Some(Value::Number(n)),
            _ => None,
        }
    }

    pub fn write(&mut self, variable: &Variable, value: Value) -> Result<(), String> {
        variable.st.write(&mut self.0, &variable.encode(value)).map_err(|e| format!("{}: {e}", variable.name()))
    }

    pub fn run_cycle(&mut self, uptime: Millis) -> Result<(), String> {
        self.0.set_fuel(Some(JUMPS_AND_CALLS_PER_CYCLE));
        let uptime = Duration::from_millis(u64::try_from(uptime.as_ms()).unwrap_or(0));
        self.0.run_round(uptime, &mut Unmeasured).map_err(|fault| explained(&fault.trap))
    }
}

fn explained(trap: &Trap) -> String {
    match trap {
        Trap::OutOfFuel => {
            format!("the program did not finish a cycle within {JUMPS_AND_CALLS_PER_CYCLE} jumps and calls: an endless loop")
        }
        other => format!("the program stopped: {other}"),
    }
}

fn without_flags(text: &str) -> String {
    let mut kept = text.to_string();
    while let Some(at) = kept.find(" (--") {
        let end = kept[at..].find(')').map_or(kept.len(), |end| at + end + 1);
        kept.replace_range(at..end, "");
    }
    kept.split_inclusive(". ").filter(|sentence| !sentence.contains("--")).collect::<String>().trim_end().to_string()
}

fn said_about_the_program(label: &str) -> Option<&str> {
    Some(label).filter(|label| !label.is_empty() && !label.contains(COMPILER_SOURCE_LINE))
}

#[cfg(test)]
mod tests {
    use super::{said_about_the_program, without_flags};

    #[test]
    fn req_plc_003_a_message_never_names_a_path_of_the_machine_that_built_iron() {
        assert_eq!(said_about_the_program("Not implemented at /home/me/.cargo/git/ironplc/dsl/src/core.rs#L12"), None);
        assert_eq!(said_about_the_program("Type declaration"), Some("Type declaration"));
    }

    #[test]
    fn req_plc_003_a_message_never_names_a_flag_iron_does_not_have() {
        assert_eq!(without_flags("Declare it so. Or allow it with --allow-this. Then build."), "Declare it so. Then build.");
        assert_eq!(without_flags("RuSTy extends CONCAT (--allow-extensible-concat)."), "RuSTy extends CONCAT.");
    }
}
