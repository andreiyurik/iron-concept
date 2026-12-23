mod addresses;
mod hints;
mod limits;
mod lists;
pub mod outline;
mod usage;

pub use limits::SOURCE_BYTES;

use iron_domain::time::Millis;
use iron_domain::{TagType, Value};
use ironplc_codegen::EmptyLookup;
use ironplc_container::Container;
use ironplc_dsl::core::{FileId, SourceSpan};
use ironplc_dsl::diagnostic::Diagnostic;
use ironplc_parser::options::{CompilerOptions, Dialect, FTrigFirstCall, StringToNumFailure, StringToNumNonNumeric};
use ironplc_parser::{parse_program, tokenize_program};
use ironplc_project::project::{MemoryBackedProject, Project};
use ironplc_vm::error::Trap;
use ironplc_vm::{Clock, Vm, VmBuffers, VmRunning};
use ironplc_vm_variables::{ReadOnlyReason, Value as StValue, ValueType, VarSection, Variable as StVariable, Variables};
use std::collections::BTreeMap;
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

pub const COMPILER: &str = "IronPLC 0.262.0";
const COMPILER_SOURCE_LINE: &str = ".rs#L";
const COMPILER_STACK_BYTES: usize = 256 << 20;
const COMPILER_TIME: Duration = Duration::from_secs(60);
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
        allow_missing_semicolon: true,
        allow_top_level_var_global: true,
        allow_constant_type_params: true,
        allow_empty_var_blocks: true,
        allow_time_as_function_name: true,
        allow_long_time_types: true,
        allow_persistent_var: true,
        allow_int_to_bool_initializer: true,
        allow_system_uptime_global: true,
        allow_cross_family_widening: true,
        allow_cross_family_conversion: true,
        allow_untyped_int_to_bit_string: true,
        allow_bit_string_arithmetic: true,
        allow_partial_access_syntax: true,
        allow_pragmas: true,
        allow_mixed_located_var_declarations: true,
        allow_constant_initializer_expressions: true,
        allow_radix_case_labels: true,
        allow_paren_string_length: true,
        allow_radix_subrange_bounds: true,
        allow_unary_plus: true,
        allow_function_call_statement: true,
        allow_function_without_return_type: true,
        allow_enum_explicit_values: true,
        allow_enum_base_type: true,
        allow_continue: true,
        allow_keywords_as_names: true,
        allow_conditional_return: true,
        allow_omitted_call_argument: true,
        allow_trailing_call_comma: true,
        allow_positional_prefix_call: true,
        allow_dotted_enum_value: true,
        policy_f_trig_first_call: FTrigFirstCall::NoEdge,
        policy_string_to_num_failure: StringToNumFailure::Zero,
        policy_string_to_num_non_numeric: StringToNumNonNumeric::IgnoreTrailing,
        ..CompilerOptions::from_dialect(Dialect::Iec61131_3Ed2)
    }
}

const FUNCTIONS_THE_COMPILER_LACKS: [(&str, &str); 2] = [
    ("time.st", "FUNCTION TIME : TIME\nTIME := __SYSTEM_UP_TIME;\nEND_FUNCTION\n"),
    ("time_to_ltime.st", "FUNCTION TIME_TO_LTIME : LTIME\nVAR_INPUT value : TIME; END_VAR\nTIME_TO_LTIME := value;\nEND_FUNCTION\n"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    Source(Vec<Problem>),
    Programs(usize),
    NoCycleTime,
    CycleTime(Duration),
    CompilerStopped,
    TimeRanOut(Duration),
    StillBusy,
    NoMemory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Input,
    Output,
    Internal,
    Global,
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
    address: Option<String>,
}

impl Variable {
    #[must_use]
    pub fn assigned(&self) -> Option<&Site> {
        self.assigned.as_ref()
    }

    #[must_use]
    pub fn address(&self) -> Option<&str> {
        self.address.as_deref()
    }

    #[must_use]
    pub fn is_writable(&self) -> bool {
        self.st.is_writable()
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
            Some(VarSection::Global) => Role::Global,
            _ => Role::Internal,
        }
    }

    #[must_use]
    pub fn is_elementary(&self) -> bool {
        self.st.value_type().is_some()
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
    counting: Option<Problem>,
}

pub struct Memory(VmBuffers);

pub struct Plc<'a>(VmRunning<'a>);

struct Unmeasured;

impl Clock for Unmeasured {
    fn now(&mut self) -> Duration {
        Duration::ZERO
    }
}

type Abandoned = Mutex<Vec<Receiver<Result<Program, Refused>>>>;

static ABANDONED: Abandoned = Mutex::new(Vec::new());

impl Program {
    pub fn compile(sources: &[(&str, &str)]) -> Result<Program, Refused> {
        Program::compile_within(COMPILER_TIME, &ABANDONED, sources)
    }

    fn compile_within(time: Duration, abandoned: &Abandoned, sources: &[(&str, &str)]) -> Result<Program, Refused> {
        {
            let mut running = abandoned.lock().unwrap_or_else(PoisonError::into_inner);
            running.retain(|compiler| matches!(compiler.try_recv(), Err(TryRecvError::Empty)));
            if !running.is_empty() {
                return Err(Refused::StillBusy);
            }
        }
        let owned: Vec<(String, String)> = sources.iter().map(|(file, text)| ((*file).to_string(), (*text).to_string())).collect();
        let (answer, compiled) = sync_channel(1);
        let compiler = std::thread::Builder::new().stack_size(COMPILER_STACK_BYTES);
        let compile = move || {
            let sources: Vec<(&str, &str)> = owned.iter().map(|(file, text)| (file.as_str(), text.as_str())).collect();
            drop(answer.send(Program::compile_here(&sources)));
        };
        compiler.spawn(compile).map_err(|_| Refused::NoMemory)?;
        match compiled.recv_timeout(time) {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Disconnected) => Err(Refused::CompilerStopped),
            Err(RecvTimeoutError::Timeout) => {
                abandoned.lock().unwrap_or_else(PoisonError::into_inner).push(compiled);
                Err(Refused::TimeRanOut(time))
            }
        }
    }

    fn compile_here(sources: &[(&str, &str)]) -> Result<Program, Refused> {
        let options = options();
        let id = |file: &str| FileId::from_string(file);
        if let Some(problem) = limits::too_large(sources) {
            return Err(Refused::Source(vec![problem]));
        }
        if !limits::memory_to_read(sources) {
            return Err(Refused::NoMemory);
        }
        let tokens: Vec<_> = sources.iter().map(|(file, text)| tokenize_program(text, &id(file), &options, 0, 0).0).collect();
        let unreadable = tokens.iter().filter_map(|tokens| limits::unreadable(tokens));
        let unreadable: Vec<Problem> = unreadable.chain(limits::too_long(&tokens)).collect();
        let unsimulated = limits::unsimulated(&tokens);
        let enough_memory = limits::memory_to_compile(&tokens);
        drop(tokens);
        if !unreadable.is_empty() {
            return Err(Refused::Source(unreadable));
        }
        if !enough_memory {
            return Err(Refused::NoMemory);
        }
        let outlines: Vec<_> = sources.iter().map(|(file, text)| (*file, *text, outline::outline(file, text))).collect();
        let addressed = outlines.iter().filter(|(_, text, _)| text.contains('%'));
        if let Some(problem) = addressed.filter_map(|(_, _, outline)| outline.as_ref().err()).next() {
            return Err(Refused::Source(vec![problem.clone()]));
        }
        let outlines: Vec<_> = outlines.iter().filter_map(|(file, text, o)| Some((*file, *text, o.as_ref().ok()?))).collect();
        let counting = addresses::assumed(&outlines).map_err(Refused::Source)?;
        let located = addresses::located(&outlines);
        let unqualified = lists::unqualified(&outlines).map_err(|problem| Refused::Source(vec![problem]))?;
        let declares = |name: &str| outlines.iter().flat_map(|(_, _, o)| &o.objects).any(|o| o.name.eq_ignore_ascii_case(name));
        let added = FUNCTIONS_THE_COMPILER_LACKS.iter().filter(|(file, _)| !declares(outline::list_name(file)));
        let sources = sources.iter().map(|(file, text)| (*file, unqualified.texts.get(*file).map_or(*text, String::as_str)));
        let sources: Vec<(&str, &str)> = sources.chain(added.copied()).collect();
        let parsed: Vec<_> = sources.iter().filter_map(|(file, text)| parse_program(text, &id(file), &options).ok()).collect();
        let declared = limits::declared(&parsed);
        if !declared.refused.is_empty() {
            return Err(Refused::Source(declared.refused));
        }
        let bare = lists::bare(&outlines, &parsed, &unqualified.written_with_a_list);
        if !bare.is_empty() {
            return Err(Refused::Source(bare));
        }
        if !limits::memory_to_expand(declared.members) {
            return Err(Refused::NoMemory);
        }
        let mut project = MemoryBackedProject::new(options);
        for (file, text) in &sources {
            project.add_source(id(file), (*text).to_string());
        }
        let compiled = ironplc_project::compile(&mut project, &EmptyLookup, Vec::new());
        let Some(container) = compiled.container else {
            if let Some(problem) = limits::broken_by_its_length(&compiled.diagnostics, &outlines) {
                return Err(Refused::Source(vec![problem]));
            }
            let problems = compiled.diagnostics.iter().map(Problem::of_the_compiler);
            return Err(Refused::Source(problems.map(|problem| hints::with_a_hint(problem, &outlines)).collect()));
        };
        if limits::jumps_may_be_wrong(&container) {
            return Err(Refused::Source(vec![limits::too_much_code(&outlines, None)]));
        }
        if limits::constants_may_be_wrong(&container) {
            return Err(Refused::Source(vec![limits::too_many_constants(&outlines)]));
        }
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
        let shared = project.analyzed_library().map(usage::of_the_globals).unwrap_or_default();
        let used = |st: &StVariable| {
            let name = st.name().to_ascii_lowercase();
            let usage = if st.section() == Some(VarSection::Global) { &shared } else { &usage };
            let address = located.get(&name).cloned();
            Variable { st: st.clone(), address, assigned: usage.assigned.get(&name).map(Site::of), read: usage.read.contains(&name) }
        };
        let variables = Variables::new(&container)
            .map(|v| v.iter().filter(|v| v.read_only_reason() != Some(ReadOnlyReason::MaintainedByVm)).map(used).collect())
            .unwrap_or_default();
        Ok(Program { container, variables, cycle, unsimulated, counting })
    }

    #[must_use]
    pub fn variables(&self) -> &[Variable] {
        &self.variables
    }

    #[must_use]
    pub fn counting_assumed(&self) -> Option<&Problem> {
        self.counting.as_ref()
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
    use super::{said_about_the_program, without_flags, Abandoned, Problem, Program, Refused, COMPILER_TIME};
    use std::sync::mpsc::sync_channel;
    use std::time::Duration;

    const TASK: &str = "CONFIGURATION c RESOURCE r ON PLC TASK t(INTERVAL := T#100ms, PRIORITY := 1); PROGRAM m WITH t : Main; END_RESOURCE END_CONFIGURATION";

    fn refused(declared: &str, body: &str) -> Problem {
        let text = format!("PROGRAM Main\nVAR\n{declared}END_VAR\n{body}END_PROGRAM\n{TASK}\n");
        match Program::compile_within(COMPILER_TIME * 10, &Abandoned::default(), &[("task.st", ""), ("main.st", &text)]) {
            Err(Refused::Source(problems)) if problems.len() == 1 => problems[0].clone(),
            other => panic!("{:?}", other.map(|_| "accepted")),
        }
    }

    #[test]
    fn req_plc_028_a_condition_whose_jump_would_land_inside_its_own_body_is_refused() {
        let body = "x := y;\nr := r + 1.0;\n".repeat(4400);
        let problem = refused("x : INT; y : INT; b : BOOL; r : REAL;\n", &format!("b := FALSE;\nIF b THEN\n{body}END_IF;\ny := 5;\n"));
        assert!(problem.message.contains("too much code to simulate; the longest is Main"), "{problem:?}");
    }

    #[test]
    fn req_plc_028_every_way_a_long_block_breaks_the_compiler_names_the_block() {
        for (opening, closing, times) in [
            ("FOR i := 1 TO 3 DO", "END_FOR;", 8300),
            ("FOR i := 1 TO 3 DO", "END_FOR;", 12_000),
            ("FOR i := 1 TO 3 DO", "END_FOR;", 20_000),
            ("FOR i := 3 TO 1 BY -1 DO", "END_FOR;", 9100),
            ("CASE i OF 1: IF b THEN", "END_IF; END_CASE;", 8700),
            ("REPEAT", "UNTIL b END_REPEAT;", 10_000),
        ] {
            let body = format!("{opening}\n{}{closing}\n", "r := r + 1;\n".repeat(times));
            let problem = refused("i : INT; b : BOOL; r : DINT;\n", &body);
            assert!(problem.message.contains("the longest is Main"), "{opening} {times}: {problem:?}");
            assert_eq!(problem.file, "main.st");
        }
    }

    #[test]
    fn req_plc_028_constants_beyond_the_last_number_are_refused() {
        let mut next = 100_000..;
        let mut sum = || format!("r := r + {};\n", next.by_ref().take(100).map(|n: i32| n.to_string()).collect::<Vec<_>>().join(" + "));
        let blocks: String = (0..22)
            .map(|k| {
                format!("FUNCTION_BLOCK C{k}\nVAR r : DINT; END_VAR\n{}END_FUNCTION_BLOCK\n", (0..30).map(|_| sum()).collect::<String>())
            })
            .collect();
        let declared: String = (0..22).map(|k| format!("c{k} : C{k};\n")).collect();
        let calls: String = (0..22).map(|k| format!("c{k}();\n")).collect();
        let text = format!("{blocks}PROGRAM Main\nVAR\n{declared}END_VAR\n{calls}END_PROGRAM\n{TASK}\n");
        let answer = Program::compile_within(COMPILER_TIME * 10, &Abandoned::default(), &[("main.st", &text)]);
        let Err(Refused::Source(problems)) = answer else { panic!("{:?}", answer.map(|_| "accepted")) };
        assert!(problems[0].message.contains("65536 different constants; the most are in C"), "{problems:?}");
        assert_eq!(problems[0].file, "main.st");
    }

    #[test]
    fn req_plc_027_no_check_starts_while_an_abandoned_one_runs() {
        let program = [("main.st", "PROGRAM Main\nEND_PROGRAM\n")];
        let (abandoned_compiler, silent) = sync_channel(1);
        let abandoned = Abandoned::new(vec![silent]);
        assert_eq!(Program::compile_within(COMPILER_TIME, &abandoned, &program).unwrap_err(), Refused::StillBusy);
        drop(abandoned_compiler);
        assert_ne!(Program::compile_within(COMPILER_TIME, &abandoned, &program).unwrap_err(), Refused::StillBusy);
        assert!(abandoned.lock().unwrap().is_empty());
    }

    #[test]
    fn req_plc_027_a_compiler_that_does_not_end_is_left_and_refused() {
        let abandoned = Abandoned::default();
        let refused = Program::compile_within(Duration::ZERO, &abandoned, &[("main.st", "PROGRAM Main\nEND_PROGRAM\n")]);
        assert_eq!(refused.unwrap_err(), Refused::TimeRanOut(Duration::ZERO));
        assert_eq!(abandoned.lock().unwrap().len(), 1);
    }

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
