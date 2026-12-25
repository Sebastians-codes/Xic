//! Who hears the microphone now: the programs that record it, from what
//! `pw-dump` says of the sound server. A sound that is linked to what they
//! listen with is to them as if it came through the microphone, whichever one
//! that is, and none of them has to be told of another.

use std::process::Command;

use serde_json::Value;

/// What a program that hears the microphone listens with.
#[derive(Clone, Debug, PartialEq)]
pub struct Listener {
    pub name: String,
    pub ports: Vec<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    pub listeners: Vec<Listener>,
    /// Where the node asked for hands over its sound.
    pub ours: Option<u32>,
    /// All links there are: from a port, to a port.
    pub links: Vec<(u32, u32)>,
}

impl Graph {
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.listeners.iter().map(|l| l.name.clone()).collect();
        names.sort();
        names.dedup();
        names
    }

    /// The ports ours is still to be linked to.
    pub fn missing(&self) -> Vec<(u32, u32)> {
        let ports = self.listeners.iter().flat_map(|l| &l.ports);
        ports.filter_map(|&to| Some((self.ours?, to))).filter(|link| !self.links.contains(link)).collect()
    }
}

/// What a program is called that says nothing of itself but how it records.
const NAMELESS: [&str; 5] = ["webrtc", "alsa plug-in", "chromium input", "audiostream", "cubeb"];

/// The name the user knows.
fn name(props: &Value) -> String {
    let text = |key: &str| props[key].as_str().unwrap_or_default().trim();
    let (own, file) = (text("application.name"), text("application.process.binary"));
    let nameless = own.is_empty() || NAMELESS.iter().any(|n| own.to_lowercase().starts_with(n));
    let file = file.rsplit(['/', '\\']).next().unwrap_or_default();
    let file = file.strip_suffix(".exe").unwrap_or(file);
    let chosen = if nameless && !file.is_empty() { file } else if own.is_empty() { text("node.name") } else { own };
    let mut letters = chosen.chars().filter(|c| !c.is_control()).take(32);
    letters.next().map_or("Something".into(), |first| first.to_uppercase().chain(letters).collect())
}

/// Reads what `pw-dump` says; `ours` is a node's name.
pub fn read(dump: &[u8], ours: &str) -> Option<Graph> {
    let all: Vec<Value> = serde_json::from_slice(dump).ok()?;
    let of = |kind: &'static str| all.iter().filter(move |o| o["type"].as_str().is_some_and(|t| t.ends_with(kind)) && o["info"].is_object());
    let number = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
    let class = |node: u32| {
        let node = of(":Node").find(|o| number(&o["id"]) == Some(node))?;
        node["info"]["props"]["media.class"].as_str()
    };
    let ports = |node: u32, way: &'static str| {
        let its = of(":Port").filter(move |o| o["info"]["direction"] == way && number(&o["info"]["props"]["node.id"]) == Some(node));
        its.filter_map(|o| number(&o["id"])).collect::<Vec<_>>()
    };
    let links: Vec<_> = of(":Link").map(|o| &o["info"]).collect();
    let records = |node: u32| {
        let its = links.iter().filter(|l| number(&l["input-node-id"]) == Some(node));
        its.filter_map(|l| class(number(&l["output-node-id"])?)).any(|c| c.starts_with("Audio/Source"))
    };
    let mut graph = Graph { links: links.iter().filter_map(|l| Some((number(&l["output-port-id"])?, number(&l["input-port-id"])?))).collect(), ..Graph::default() };
    for node in of(":Node") {
        let (Some(id), props) = (number(&node["id"]), &node["info"]["props"]) else { continue };
        if !ours.is_empty() && props["node.name"] == ours {
            graph.ours = ports(id, "output").first().copied();
        }
        // What is linked to another node of its own only hands the microphone
        // on, as what takes the noise out of it does: who hears that is asked.
        let hands_on = !props["node.link-group"].is_null();
        if props["media.class"] == "Stream/Input/Audio" && !hands_on && records(id) {
            graph.listeners.push(Listener { name: name(props), ports: ports(id, "input") });
        }
    }
    Some(graph)
}

/// Looks who hears it now, which takes about ten milliseconds.
pub fn look(ours: &str) -> Option<Graph> {
    let said = Command::new("pw-dump").stderr(std::process::Stdio::null()).output().ok().filter(|o| o.status.success())?;
    read(&said.stdout, ours)
}

/// Links a port to another; whether it could be.
pub fn link((from, to): (u32, u32)) -> bool {
    let mut link = Command::new("pw-link");
    link.args([from.to_string(), to.to_string()]).stderr(std::process::Stdio::null()).stdout(std::process::Stdio::null());
    link.status().is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn node(id: u32, class: &str, more: Value) -> Value {
        let mut props = json!({ "media.class": class });
        props.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({ "id": id, "type": "PipeWire:Interface:Node", "info": { "props": props } })
    }

    fn port(id: u32, node: u32, way: &str) -> Value {
        json!({ "id": id, "type": "PipeWire:Interface:Port", "info": { "direction": way, "props": { "node.id": node } } })
    }

    fn link(from: (u32, u32), to: (u32, u32)) -> Value {
        json!({ "id": 900 + from.1, "type": "PipeWire:Interface:Link", "info": { "output-node-id": from.0, "output-port-id": from.1, "input-node-id": to.0, "input-port-id": to.1 } })
    }

    /// A microphone, speakers, and `more`.
    fn graph(more: &[Value]) -> Graph {
        let mut all = vec![node(1, "Audio/Source", json!({ "node.name": "mic" })), port(10, 1, "output"), node(2, "Audio/Sink", json!({ "node.name": "speakers" })), port(20, 2, "output")];
        all.extend_from_slice(more);
        read(Value::from(all).to_string().as_bytes(), "xsboard-1").unwrap()
    }

    #[test]
    fn who_records_the_microphone_hears_it() {
        let discord = [node(3, "Stream/Input/Audio", json!({ "application.name": "WEBRTC VoiceEngine", "application.process.binary": "Discord" })), port(30, 3, "input"), port(31, 3, "output"), link((1, 10), (3, 30))];
        let ours = [node(9, "Stream/Output/Audio/Internal", json!({ "node.name": "xsboard-1" })), port(90, 9, "output")];
        let all = [&discord[..], &ours].concat();
        let graph = graph(&all);
        assert_eq!(graph.listeners, [Listener { name: "Discord".into(), ports: vec![30] }]);
        assert_eq!(graph.missing(), [(90, 30)]);
        let linked = self::graph(&[&all[..], &[link((9, 90), (3, 30))]].concat());
        assert_eq!((linked.missing(), linked.names()), (vec![], vec!["Discord".to_string()]));
    }

    #[test]
    fn who_records_the_speakers_or_nothing_does_not_nor_what_hands_it_on() {
        let stream = |id: u32, more: Value| [node(id, "Stream/Input/Audio", more), port(id * 10, id, "input")];
        let visual = [&stream(3, json!({}))[..], &[link((2, 20), (3, 30))]].concat();
        let muted = stream(4, json!({}));
        let filter = [&stream(5, json!({ "node.link-group": "filter-1" }))[..], &[link((1, 10), (5, 50))]].concat();
        let speech = [node(6, "Audio/Source/Virtual", json!({})), port(60, 6, "output")];
        let game = [&stream(7, json!({ "application.name": "Overwatch" }))[..], &[link((6, 60), (7, 70))]].concat();
        let graph = graph(&[&visual[..], &muted, &filter, &speech, &game].concat());
        assert_eq!(graph.names(), ["Overwatch"]);
        assert_eq!((graph.ours, graph.missing()), (None, vec![]));
    }

    #[test]
    fn they_have_the_names_the_user_knows() {
        let named = |own: &str, file: &str| name(&json!({ "application.name": own, "application.process.binary": file, "node.name": "n" }));
        assert_eq!(named("OBS", "obs"), "OBS");
        assert_eq!(named("ALSA plug-in [Overwatch.exe]", "C:\\Games\\Overwatch.exe"), "Overwatch");
        assert_eq!((named("", "teamspeak"), named("", "")), ("Teamspeak".into(), "N".into()));
    }

    #[test]
    fn rejects_what_is_no_dump() {
        assert_eq!((read(b"", "a"), read(b"{}", "a")), (None, None));
        assert_eq!(read(b"[{},{\"type\":\":Node\",\"info\":{}}]", "a"), Some(Graph::default()));
    }
}
