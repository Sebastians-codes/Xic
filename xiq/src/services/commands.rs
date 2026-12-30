//! What the user has keys start: apps and commands, in
//! `$XDG_STATE_HOME/xiq/commands.json`. xic is only told which keys they are
//! (`binds`, as `Mod+B=shell`) and says when one is pressed: what it is for
//! stays here.

use std::path::PathBuf;

use serde_json::{json, Value};

/// What a key starts.
#[derive(Clone, Debug, PartialEq)]
pub enum Run {
    /// An app by its desktop id, so that it starts as it is installed then.
    App(String),
    /// A line for the shell.
    Line(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    pub id: u32,
    pub name: String,
    pub run: Run,
    /// As xic writes it; none once something else took it.
    pub key: Option<String>,
}

/// All of them, and where they are kept. With no path nothing is written.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Commands {
    path: Option<PathBuf>,
    pub all: Vec<Command>,
    /// Those that a newer xiq wrote: they stay in the file.
    odd: Vec<Value>,
}

fn read(value: &Value) -> Option<Command> {
    let text = |name: &str| value[name].as_str().map(String::from);
    let run = text("app").map(Run::App).or_else(|| text("run").map(Run::Line))?;
    Some(Command { id: value["id"].as_u64()?.try_into().ok()?, name: text("name")?, run, key: text("key") })
}

fn written(command: &Command) -> Value {
    let (kind, what) = match &command.run {
        Run::App(id) => ("app", id),
        Run::Line(line) => ("run", line),
    };
    json!({ "id": command.id, "name": command.name, "key": command.key, kind: what })
}

impl Commands {
    /// The user's.
    pub fn load() -> Self {
        crate::services::state::file("commands.json").map_or_else(Self::default, Self::at)
    }

    /// Those in the file at `path`. One that cannot be read is put aside, not
    /// written over.
    pub fn at(path: PathBuf) -> Self {
        let read_all = |bytes: Vec<u8>| serde_json::from_slice::<Vec<Value>>(&bytes).map_err(|why| why.to_string());
        let values = match std::fs::read(&path) {
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            read => read.map_err(|why| why.to_string()).and_then(read_all),
        };
        let values = values.unwrap_or_else(|why| {
            let aside = path.with_extension("json.broken");
            eprintln!("xiq: {}: cannot be read ({why}), and is kept as {}", path.display(), aside.display());
            let _ = std::fs::rename(&path, aside);
            Vec::new()
        });
        let (known, odd): (Vec<Value>, Vec<Value>) = values.into_iter().partition(|v| read(v).is_some());
        Self { path: Some(path), all: known.iter().filter_map(read).collect(), odd }
    }

    /// Whole or not at all: beside it first, then into its place.
    pub fn save(&self) {
        let Some(path) = &self.path else { return };
        let beside = path.with_extension("json.new");
        let all: Vec<Value> = self.all.iter().map(written).chain(self.odd.iter().cloned()).collect();
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&beside, Value::Array(all).to_string()))
            .and_then(|()| std::fs::rename(&beside, path));
        if let Err(why) = written {
            eprintln!("xiq: the commands of keys are not saved ({}: {why})", path.display());
        }
    }

    /// A number that none has.
    pub fn free(&self) -> u32 {
        let odd = self.odd.iter().filter_map(|v| v["id"].as_u64()?.try_into().ok());
        self.all.iter().map(|c| c.id).chain(odd).max().map_or(1, |most| most.saturating_add(1))
    }

    pub fn on(&self, key: &str) -> Option<&Command> {
        self.all.iter().find(|c| c.key.as_deref() == Some(key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("xiq-commands-{name}-{}.json", std::process::id()))
    }

    #[test]
    fn what_is_saved_comes_back_with_what_a_newer_one_wrote() {
        let path = file("kept");
        std::fs::write(&path, r#"[{"id":7,"name":"Later","dance":1}]"#).unwrap();
        let mut commands = Commands::at(path.clone());
        assert!(commands.all.is_empty() && commands.free() == 8);
        commands.all = vec![
            Command { id: 8, name: "Firefox".into(), run: Run::App("firefox.desktop".into()), key: Some("Mod+B".into()) },
            Command { id: 9, name: "foot -e htop".into(), run: Run::Line("foot -e htop".into()), key: None },
        ];
        commands.save();
        let again = Commands::at(path.clone());
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(again, commands);
        assert!(text.contains("dance"), "{text}");
        assert_eq!(again.on("Mod+B").map(|c| c.id), Some(8));
        assert_eq!(again.on("Mod+C"), None);
    }

    #[test]
    fn a_file_that_is_no_list_is_put_aside() {
        let path = file("odd");
        std::fs::write(&path, "{ mine }").unwrap();
        let mut commands = Commands::at(path.clone());
        commands.all.push(Command { id: 1, name: "a".into(), run: Run::Line("a".into()), key: None });
        commands.save();
        let aside = path.with_extension("json.broken");
        let text = std::fs::read_to_string(&aside).unwrap();
        let again = Commands::at(path.clone());
        for path in [path, aside] {
            let _ = std::fs::remove_file(path);
        }
        assert_eq!((text.as_str(), again), ("{ mine }", commands));
        assert_eq!(Commands::at(file("none")).all, []);
    }
}
