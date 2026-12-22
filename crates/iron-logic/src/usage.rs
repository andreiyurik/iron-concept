use ironplc_dsl::common::{Library, LibraryElementKind, VarDecl, VariableType};
use ironplc_dsl::configuration::ProgramConfiguration;
use ironplc_dsl::core::{Id, Located, SourceSpan};
use ironplc_dsl::textual::{
    Assignment, Expr, ExprKind, For, Function, LateBound, NamedVariable, Output, ParamAssignmentKind, SymbolicVariableKind, Variable,
};
use ironplc_dsl::visitor::Visitor;
use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;

#[derive(Default)]
pub struct Usage {
    pub assigned: BTreeMap<String, SourceSpan>,
    pub read: BTreeSet<String>,
}

pub fn of_the_program(library: &Library) -> Usage {
    let mut instance = Instance::default();
    let Ok(()) = instance.walk(library);
    let program = library.elements.iter().find_map(|element| match element {
        LibraryElementKind::ProgramDeclaration(p) if Some(&p.name.lower_case) == instance.type_name.as_ref() => Some(p),
        _ => None,
    });
    let Some(program) = program else { return Usage::default() };
    let mut body = Body { in_outs: in_outs_of_functions(library), usage: Usage::default() };
    let Ok(()) = body.visit_function_block_body_kind(&program.body);
    body.usage
}

pub fn of_the_globals(library: &Library) -> Usage {
    let in_outs = in_outs_of_functions(library);
    let mut all = Usage::default();
    for element in &library.elements {
        let mut body = Body { in_outs: in_outs.clone(), usage: Usage::default() };
        let variables = match element {
            LibraryElementKind::ProgramDeclaration(p) => {
                let Ok(()) = body.visit_function_block_body_kind(&p.body);
                &p.variables
            }
            LibraryElementKind::FunctionBlockDeclaration(f) => {
                let Ok(()) = body.visit_function_block_body_kind(&f.body);
                &f.variables
            }
            LibraryElementKind::FunctionDeclaration(f) => {
                f.body.iter().for_each(|statement| {
                    let Ok(()) = body.visit_stmt_kind(statement);
                });
                &f.variables
            }
            _ => continue,
        };
        let own = variables.iter().filter(|v| v.var_type != VariableType::External);
        let own: BTreeSet<&str> = own.filter_map(|v| Some(v.identifier.symbolic_id()?.lower_case.as_str())).collect();
        let shared = |name: &String| !own.contains(name.as_str());
        for (name, site) in body.usage.assigned.into_iter().filter(|(name, _)| shared(name)) {
            all.assigned.entry(name).or_insert(site);
        }
        all.read.extend(body.usage.read.into_iter().filter(shared));
    }
    all
}

#[derive(Default)]
struct Instance {
    type_name: Option<String>,
}

impl Visitor<Infallible> for Instance {
    type Value = ();

    fn visit_program_configuration(&mut self, node: &ProgramConfiguration) -> Result<(), Infallible> {
        self.type_name = Some(node.type_name.lower_case.clone());
        Ok(())
    }
}

fn in_outs_of_functions(library: &Library) -> BTreeMap<String, BTreeSet<String>> {
    let named = |variables: &[VarDecl]| {
        let in_outs = variables.iter().filter(|v| v.var_type == VariableType::InOut);
        in_outs.filter_map(|v| Some(v.identifier.symbolic_id()?.lower_case.clone())).collect()
    };
    let declared = library.elements.iter().filter_map(|element| match element {
        LibraryElementKind::FunctionDeclaration(f) => Some((f.name.lower_case.clone(), named(&f.variables))),
        _ => None,
    });
    declared.collect()
}

struct Body {
    in_outs: BTreeMap<String, BTreeSet<String>>,
    usage: Usage,
}

impl Body {
    fn assign(&mut self, name: &Id) {
        self.usage.assigned.entry(name.lower_case.clone()).or_insert_with(|| name.span());
    }

    fn assign_target(&mut self, target: &Variable) -> Result<(), Infallible> {
        if let Variable::Symbolic(symbolic) = target {
            root(symbolic).into_iter().for_each(|name| self.assign(name));
            if !matches!(symbolic, SymbolicVariableKind::Named(_)) {
                return self.visit_symbolic_variable_kind(symbolic);
            }
        }
        Ok(())
    }

    fn assign_in_outs(&mut self, function: &Function) {
        let Some(in_outs) = self.in_outs.get(&function.name.lower_case) else { return };
        let bound = function.param_assignment.iter().filter_map(|param| match param {
            ParamAssignmentKind::NamedInput(input) if in_outs.contains(&input.name.lower_case) => passed(&input.expr),
            _ => None,
        });
        for variable in bound.cloned().collect::<Vec<_>>() {
            self.assign(&variable);
        }
    }
}

fn root(variable: &SymbolicVariableKind) -> Option<&Id> {
    match variable {
        SymbolicVariableKind::Named(named) => Some(&named.name),
        SymbolicVariableKind::Array(array) => root(&array.subscripted_variable),
        SymbolicVariableKind::Structured(member) => root(&member.record),
        SymbolicVariableKind::BitAccess(bit) => root(&bit.variable),
        SymbolicVariableKind::PartialAccess(part) => root(&part.variable),
        SymbolicVariableKind::Deref(_) | SymbolicVariableKind::SelfRef(_) => None,
    }
}

fn passed(expr: &Expr) -> Option<&Id> {
    match &expr.kind {
        ExprKind::Variable(Variable::Symbolic(symbolic)) => root(symbolic),
        ExprKind::Expression(inner) => passed(inner),
        _ => None,
    }
}

impl Visitor<Infallible> for Body {
    type Value = ();

    fn visit_assignment(&mut self, node: &Assignment) -> Result<(), Infallible> {
        self.assign_target(&node.target)?;
        self.visit_expr(&node.value)
    }

    fn visit_output(&mut self, node: &Output) -> Result<(), Infallible> {
        self.assign_target(&node.tgt)
    }

    fn visit_for(&mut self, node: &For) -> Result<(), Infallible> {
        self.assign(&node.control);
        node.recurse_visit(self)
    }

    fn visit_function(&mut self, node: &Function) -> Result<(), Infallible> {
        self.assign_in_outs(node);
        node.recurse_visit(self)
    }

    fn visit_named_variable(&mut self, node: &NamedVariable) -> Result<(), Infallible> {
        self.usage.read.insert(node.name.lower_case.clone());
        Ok(())
    }

    fn visit_late_bound(&mut self, node: &LateBound) -> Result<(), Infallible> {
        self.usage.read.insert(node.value.lower_case.clone());
        Ok(())
    }
}
