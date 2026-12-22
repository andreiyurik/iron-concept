use super::{namespace, vendor, Exchange, FIXED_TIME, GLOBALS, PLAIN_TEXT, PRODUCT, XHTML};
use iron_logic::outline::{Configuration, Content, Initial, Kind, Object, Scope, Section, Storage, Type, Variable};
use std::fmt::Write;

struct Xml {
    out: String,
    open: Vec<String>,
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

fn attribute(text: &str) -> String {
    escaped(text).replace('\n', "&#10;").replace('\r', "&#13;").replace('\t', "&#9;")
}

impl Xml {
    fn tag(&mut self, name: &str, attributes: &[(&str, &str)], end: &str) {
        let _ = write!(self.out, "{}<{name}", "  ".repeat(self.open.len()));
        for (key, value) in attributes {
            let _ = write!(self.out, " {key}=\"{}\"", attribute(value));
        }
        let _ = writeln!(self.out, "{end}>");
    }

    fn empty(&mut self, name: &str, attributes: &[(&str, &str)]) {
        self.tag(name, attributes, " /");
    }

    fn within(&mut self, name: &str, attributes: &[(&str, &str)], inner: impl FnOnce(&mut Xml)) {
        self.tag(name, attributes, "");
        self.open.push(name.to_string());
        inner(self);
        self.open.pop();
        let _ = writeln!(self.out, "{}</{name}>", "  ".repeat(self.open.len()));
    }

    fn plain(&mut self, text: &str) {
        let indent = "  ".repeat(self.open.len());
        let _ = writeln!(self.out, "{indent}<xhtml xmlns=\"{XHTML}\">{}</xhtml>", escaped(&text.replace("\r\n", "\n")));
    }

    fn vendor(&mut self, name: &str, inner: impl FnOnce(&mut Xml)) {
        self.within("data", &[("name", &vendor(name)), ("handleUnknown", "implementation")], inner);
    }

    fn plain_declaration(&mut self, text: &str) {
        self.within("addData", &[], |xml| {
            xml.vendor(PLAIN_TEXT, |xml| xml.within("InterfaceAsPlainText", &[], |xml| xml.plain(text)));
        });
    }

    fn ty(&mut self, element: &str, ty: &Type) {
        self.within(element, &[], |xml| match ty {
            Type::Elementary(name) => xml.empty(name, &[]),
            Type::Named(name) => xml.empty("derived", &[("name", name)]),
            Type::Text { wide, length } => {
                let length: Vec<(&str, &str)> = length.iter().map(|length| ("length", length.as_str())).collect();
                xml.empty(if *wide { "wstring" } else { "string" }, &length);
            }
            Type::Array { dimensions, of } => xml.within("array", &[], |xml| {
                dimensions.iter().for_each(|(lower, upper)| xml.empty("dimension", &[("lower", lower), ("upper", upper)]));
                xml.ty("baseType", of);
            }),
            Type::Subrange { of, lower, upper } => {
                let unsigned = matches!(of.as_ref(), Type::Elementary(name) if name.starts_with('U'));
                xml.within(if unsigned { "subrangeUnsigned" } else { "subrangeSigned" }, &[], |xml| {
                    xml.empty("range", &[("lower", lower), ("upper", upper)]);
                    xml.ty("baseType", of);
                });
            }
            Type::Enumeration(values) => xml.within("enum", &[], |xml| {
                xml.within("values", &[], |xml| values.iter().for_each(|value| xml.empty("value", &[("name", value)])));
            }),
            Type::Structure(members) => xml.within("struct", &[], |xml| xml.variables(members)),
        });
    }

    fn initial(&mut self, initial: &Initial) {
        match initial {
            Initial::Simple(value) => self.empty("simpleValue", &[("value", value)]),
            Initial::Array(values) => self.within("arrayValue", &[], |xml| {
                for (count, value) in values {
                    let count: Vec<(&str, &str)> = count.iter().map(|count| ("repetitionValue", count.as_str())).collect();
                    xml.within("value", &count, |xml| xml.initial(value));
                }
            }),
            Initial::Structure(members) => self.within("structValue", &[], |xml| {
                members.iter().for_each(|(name, value)| xml.within("value", &[("member", name)], |xml| xml.initial(value)));
            }),
        }
    }

    fn initial_value(&mut self, initial: Option<&Initial>) {
        initial.into_iter().for_each(|value| self.within("initialValue", &[], |xml| xml.initial(value)));
    }

    fn variables(&mut self, variables: &[Variable]) {
        for variable in variables {
            self.within("variable", &[("name", &variable.name)], |xml| {
                xml.ty("type", &variable.ty);
                xml.initial_value(variable.initial.as_ref());
            });
        }
    }

    fn section(&mut self, section: &Section, name: Option<&str>) {
        let storage = section.storage.map(|storage| match storage {
            Storage::Constant => ("constant", "true"),
            Storage::Retain => ("retain", "true"),
            Storage::NonRetain => ("nonretain", "true"),
        });
        let attributes: Vec<(&str, &str)> = name.map(|name| ("name", name)).into_iter().chain(storage).collect();
        self.within(element(section.scope), &attributes, |xml| xml.variables(&section.variables));
    }

    fn data_type(&mut self, name: &str, ty: &Type, initial: Option<&Initial>, plain: &str) {
        self.within("dataType", &[("name", name)], |xml| {
            xml.ty("baseType", ty);
            xml.initial_value(initial);
            xml.plain_declaration(plain);
        });
    }

    fn unit(&mut self, object: &Object, returns: Option<&Type>, sections: &[Section], text: &str) {
        let kind = match object.kind {
            Kind::Function => "function",
            Kind::FunctionBlock => "functionBlock",
            _ => "program",
        };
        self.within("pou", &[("name", &object.name), ("pouType", kind)], |xml| {
            xml.within("interface", &[], |xml| {
                returns.into_iter().for_each(|ty| xml.ty("returnType", ty));
                sections.iter().for_each(|section| xml.section(section, None));
            });
            xml.within("body", &[], |xml| xml.within("ST", &[], |xml| xml.plain(&text[object.body.clone()])));
            xml.plain_declaration(&text[object.declaration.clone()]);
        });
    }

    fn configuration(&mut self, name: &str, configuration: &Configuration) {
        self.within("configuration", &[("name", name)], |xml| {
            xml.within("resource", &[("name", &configuration.resource)], |xml| {
                for task in &configuration.tasks {
                    let interval = format!("PT{}S", task.interval_us as f64 / 1e6);
                    xml.within("task", &[("name", &task.name), ("interval", &interval), ("priority", &task.priority)], |xml| {
                        for instance in &task.programs {
                            xml.empty("pouInstance", &[("name", &instance.program), ("typeName", &instance.program)]);
                        }
                    });
                }
            });
        });
    }
}

pub fn element(scope: Scope) -> &'static str {
    match scope {
        Scope::Input => "inputVars",
        Scope::Output => "outputVars",
        Scope::InOut => "inOutVars",
        Scope::Local => "localVars",
        Scope::Temp => "tempVars",
        Scope::External => "externalVars",
        Scope::Global => "globalVars",
    }
}

pub fn document(name: &str, exchange: &Exchange) -> String {
    let mut xml = Xml { out: "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n".to_string(), open: Vec::new() };
    let objects = || exchange.sources.iter().flat_map(|(_, text, outline)| outline.objects.iter().map(move |object| (*text, object)));
    let configurations = || {
        objects().filter_map(|(_, object)| match &object.content {
            Content::Configuration(configuration) => Some((object.name.as_str(), configuration)),
            _ => None,
        })
    };
    xml.within("project", &[("xmlns", &namespace())], |xml| {
        let version = env!("CARGO_PKG_VERSION");
        let header = [("companyName", ""), ("productName", PRODUCT), ("productVersion", version), ("creationDateTime", FIXED_TIME)];
        xml.empty("fileHeader", &header);
        xml.within("contentHeader", &[("name", name)], |xml| {
            xml.within("coordinateInfo", &[], |xml| {
                ["fbd", "ld", "sfc"].iter().for_each(|view| xml.within(view, &[], |xml| xml.empty("scaling", &[("x", "1"), ("y", "1")])));
            });
        });
        xml.within("types", &[], |xml| {
            xml.within("dataTypes", &[], |xml| {
                for (text, object) in objects() {
                    if let Content::Type { ty, initial } = &object.content {
                        xml.data_type(&object.name, ty, initial.as_ref(), &super::standalone_type(text, object));
                    }
                }
            });
            xml.within("pous", &[], |xml| {
                for (text, object) in objects() {
                    if let Content::Unit { returns, sections } = &object.content {
                        xml.unit(object, returns.as_ref(), sections, text);
                    }
                }
            });
        });
        xml.within("instances", &[], |xml| {
            xml.within("configurations", &[], |xml| configurations().for_each(|(name, c)| xml.configuration(name, c)));
        });
        let globals: Vec<(String, &Section)> = configurations()
            .flat_map(|(name, c)| c.globals.iter().enumerate().map(move |(n, section)| (format!("{name}_globals_{}", n + 1), section)))
            .collect();
        if !globals.is_empty() {
            xml.within("addData", &[], |xml| {
                for (name, section) in &globals {
                    xml.vendor(GLOBALS, |xml| xml.section(section, Some(name)));
                }
            });
        }
    });
    xml.out
}

pub fn unwritable(text: &str) -> Option<usize> {
    let allowed = |c: char| matches!(c, '\t' | '\n' | '\r') || (c >= ' ' && !matches!(c, '\u{fffe}' | '\u{ffff}'));
    text.char_indices().find(|(at, c)| !allowed(*c) || (*c == '\r' && !text[at + 1..].starts_with('\n'))).map(|(at, _)| at)
}
