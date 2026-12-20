use super::sdk::{Context, Event, Reply, Value, json};

pub fn handle(ctx: &mut Context, event: Event) -> Reply {
    match event {
        Event::Command {
            name: "configure",
            input,
        } => ctx.configure(input),
        Event::Command { name: "greet", .. } => {
            let count = ctx.get("count").as_u64().unwrap_or(0).saturating_add(1);
            ctx.put("count", json!(count))?;
            let greeting = if ctx.preference("compact") {
                "Hi"
            } else {
                "Hello from Fridae"
            };
            Ok(json!(format!("{greeting} #{count}")))
        }
        Event::Command { .. } => Err("Unknown greeting command.".into()),
        _ => Ok(Value::Null),
    }
}
