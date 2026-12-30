//! Keeps this computer quiet on headphones that another device is playing on.
//!
//! They go to whoever sends them sound, so a notification here would stop the music there. So
//! would nothing at all: browsers keep an output open for ten seconds after a pause, and PipeWire
//! starts it again five seconds after losing it. Meanwhile, what sounds here goes to an output
//! that leads nowhere. It belongs to a process that ends with PodStudio, and then WirePlumber
//! goes back to the headphones by itself.

use crate::audio::{run_cmd, set_default_sink};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub const NODE: &str = "podstudio_away";
/// Longer than any notification.
const LASTING: Duration = Duration::from_secs(2);

pub struct Away {
    process: Child,
    sink: String,
    /// Streams that don't count: there from before, or already told about.
    known: HashSet<u64>,
    heard: HashMap<u64, Instant>,
}

fn default_sink() -> String {
    run_cmd("pactl", &["get-default-sink"]).1.trim().to_string()
}

fn list(what: &str) -> Vec<Value> {
    serde_json::from_str(&run_cmd("pactl", &["-f", "json", "list", what]).1).unwrap_or_default()
}

/// The streams that are sounding on `NODE`.
fn sounding(sinks: &[Value], streams: &[Value]) -> HashSet<u64> {
    let Some(node) = sinks.iter().find(|s| s["name"] == NODE) else { return HashSet::new() };
    streams
        .iter()
        .filter(|s| s["sink"] == node["index"] && s["corked"] == false)
        .filter_map(|s| s["index"].as_u64())
        .collect()
}

impl Away {
    /// Takes the sound off `sink`. Does nothing if it isn't the output in use.
    ///
    /// Call it from a thread that lasts: the output goes away with it.
    pub fn start(sink: &str) -> Option<Self> {
        if default_sink() != sink {
            return None;
        }
        let node = format!(
            "{{ factory.name=support.null-audio-sink node.name={NODE} \
             node.description=\"PodStudio (headphones in use elsewhere)\" media.class=Audio/Sink \
             audio.position=[ FL FR ] priority.session=1 }}"
        );
        let mut cmd = Command::new("pw-cli");
        cmd.args(["-m", "create-node", "adapter", &node])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        unsafe {
            cmd.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let mut away = Self {
            process: cmd.spawn().ok()?,
            sink: sink.into(),
            known: HashSet::new(),
            heard: HashMap::new(),
        };
        let there = (0..40).any(|_| {
            std::thread::sleep(Duration::from_millis(25));
            run_cmd("pactl", &["list", "short", "sinks"]).1.contains(NODE)
        });
        if !there || !set_default_sink(NODE) {
            return None;
        }
        // What was sounding takes a moment to move.
        std::thread::sleep(Duration::from_millis(400));
        away.known = sounding(&list("sinks"), &list("sink-inputs"));
        Some(away)
    }

    /// Whether it's still the output in use: the user may have picked another.
    pub fn is_used(&self) -> bool {
        default_sink() == NODE
    }

    pub fn sink(&self) -> &str {
        &self.sink
    }

    /// Whether something new has been sounding for a while: a game or a call, not a
    /// notification. Says so once for each.
    pub fn has_new_sound(&mut self) -> bool {
        let now = sounding(&list("sinks"), &list("sink-inputs"));
        self.notice(&now, Instant::now())
    }

    fn notice(&mut self, sounding: &HashSet<u64>, now: Instant) -> bool {
        self.known.retain(|s| sounding.contains(s));
        self.heard.retain(|s, _| sounding.contains(s));
        for new in sounding.difference(&self.known) {
            self.heard.entry(*new).or_insert(now);
        }
        let lasting: Vec<u64> =
            self.heard.iter().filter(|(_, since)| now - **since >= LASTING).map(|(s, _)| *s).collect();
        for stream in &lasting {
            self.heard.remove(stream);
            self.known.insert(*stream);
        }
        !lasting.is_empty()
    }
}

impl Drop for Away {
    fn drop(&mut self) {
        if self.is_used() {
            set_default_sink(&self.sink);
            // Let what sounds move before its output goes away.
            std::thread::sleep(Duration::from_millis(150));
        }
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// Whether the sound should be kept off the headphones. After the other device stops, for a
/// little longer: it may just be between songs.
pub fn is_needed(busy: bool, playing_here: bool, holding: bool, free_for: f64) -> bool {
    busy || (holding && !playing_here && (0.0..3.0).contains(&free_for))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn counts_only_what_sounds_there() {
        let sinks = [json!({"index": 7, "name": "speakers"}), json!({"index": 9, "name": NODE})];
        let streams = [
            json!({"index": 1, "sink": 9, "corked": false}),
            json!({"index": 2, "sink": 9, "corked": true}),
            json!({"index": 3, "sink": 7, "corked": false}),
        ];
        assert_eq!(sounding(&sinks, &streams), HashSet::from([1]));
        assert!(sounding(&sinks[..1], &streams).is_empty());
    }

    #[test]
    fn only_new_sounds_that_last_matter() {
        let mut away = Away {
            process: Command::new("true").spawn().unwrap(),
            sink: String::new(),
            known: HashSet::from([1]),
            heard: HashMap::new(),
        };
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        assert!(!away.notice(&HashSet::from([1]), at(0)));
        // A notification.
        assert!(!away.notice(&HashSet::from([1, 2]), at(1)));
        assert!(!away.notice(&HashSet::from([1]), at(2)));
        // A game, once.
        assert!(!away.notice(&HashSet::from([1, 3]), at(3)));
        assert!(away.notice(&HashSet::from([1, 3]), at(5)));
        assert!(!away.notice(&HashSet::from([1, 3]), at(9)));
        // What was there stopped, and started again.
        assert!(!away.notice(&HashSet::from([3]), at(10)));
        assert!(!away.notice(&HashSet::from([1, 3]), at(11)));
        assert!(away.notice(&HashSet::from([1, 3]), at(13)));
    }

    #[test]
    fn lasts_as_long_as_the_other_device_plays() {
        assert!(is_needed(true, false, false, 0.0));
        assert!(is_needed(true, true, true, 0.0), "until the headphones are ours");
        assert!(is_needed(false, false, true, 1.0), "between songs");
        assert!(!is_needed(false, false, true, 3.5));
        assert!(!is_needed(false, true, true, 0.1), "play pressed here");
        assert!(!is_needed(false, false, false, 0.1));
    }
}
