use super::sdk::{Context, Event, Reply, Value};

pub fn handle(ctx: &mut Context, event: Event) -> Reply {
    match event {
        Event::Command {
            name: "configure",
            input,
        } => ctx.configure(input),
        Event::Command { .. } => Err("Unknown plugin command.".into()),
        _ => Ok(Value::Null),
    }
}
