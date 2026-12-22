use crate::edit::{inline, Member, Value};
use iron_config::dashboard::{Button, Show, Widget};

#[must_use]
pub fn yaml(title: Option<&Value>, widgets: &[Widget]) -> String {
    let title = title.map(|title| format!("title: {}\n", inline(title)));
    let widgets = widgets.iter().map(|widget| format!("  - {}\n", inline(&Value::Map(written(widget)))));
    title.into_iter().chain(["widgets:\n".to_string()]).chain(widgets).collect()
}

#[must_use]
pub fn written(widget: &Widget) -> Vec<Member> {
    let text = |text: &String| Value::Text(text.clone());
    let texts = |texts: &[String]| Value::Seq(texts.iter().map(text).collect());
    let mut fields = vec![Member::new("type", Value::Raw(widget.show.name().into()))];
    let mut add = |key: &str, value: Option<Value>| fields.extend(value.map(|value| Member::new(key, value)));
    match &widget.show {
        Show::Numeric { tag } => add("tag", Some(text(tag))),
        Show::Status { tag, when_true, when_false } => {
            add("tag", Some(text(tag)));
            add("when_true", when_true.as_ref().map(text));
            add("when_false", when_false.as_ref().map(text));
        }
        Show::Trend { tags, span } => {
            add("tags", Some(texts(tags)));
            add("span", Some(Value::Raw(span.clone())));
        }
        Show::AlarmPanel { areas } => add("areas", (!areas.is_empty()).then(|| texts(areas))),
        Show::Mimic { mimic } => add("mimic", Some(text(mimic))),
        Show::Faceplate { area, .. } => add("area", Some(text(area))),
        Show::CommandButton { command, buttons } => {
            let button =
                |b: &Button| Value::Map(vec![Member::new("value", Value::Raw(b.value.to_string())), Member::new("label", text(&b.label))]);
            add("command", Some(text(command)));
            add("buttons", Some(Value::Seq(buttons.iter().map(button).collect())));
        }
        Show::Setpoint { command } => add("command", Some(text(command))),
        Show::Heading { text: shown } | Show::Text { text: shown } => add("text", Some(text(shown))),
    }
    add("title", widget.title.as_ref().map(text));
    add("width", (widget.width != widget.show.spec().width).then(|| Value::Raw(widget.width.name().into())));
    fields
}
