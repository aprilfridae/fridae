use super::sdk::{Context, Event, Reply, Value};

pub fn handle(ctx: &mut Context, event: Event) -> Reply {
    match event {
        Event::Disabled | Event::Removed => ctx.pause_publishing(true),
        Event::Command { name: "resume", .. } => ctx.pause_publishing(false),
        Event::Command { .. } => Err("Unknown posting command.".into()),
        // Re-enabling or reinstalling must not publish an overdue video.
        _ => Ok(Value::Null),
    }
}
