//! The commands of `apps/local`, received as JSON messages. Quick ones run at once, in
//! order; those that may wait for a disk run on a few threads of their own.

use anyhow::{Context, Result, anyhow};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use session::{Event, Paths, Session, Table, TableFormat};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};

const DISK_THREADS: usize = 3;
/// Files that the page downloads or hands over. Emptied at every start.
const EXCHANGE: &str = "/tmp/exchange";

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
enum Message {
    Invoke { id: u32, cmd: String, #[serde(default)] args: Args },
    Midi { port: String, bytes: Vec<u8> },
    MidiPorts { ports: Vec<String> },
    AudioLost,
    /// The page wants memory for an audio thread.
    AudioThread { id: u32, tls: usize },
}

#[derive(Default, Deserialize)]
struct Args(Map<String, Value>);

impl Args {
    /// Missing arguments count as null, as in Tauri.
    fn get<T: DeserializeOwned>(&mut self, name: &str) -> Result<T> {
        serde_json::from_value(self.0.remove(name).unwrap_or_default()).with_context(|| format!("wrong argument {name}"))
    }
}

enum Answer {
    Json(Value),
    Bytes(Vec<u8>),
}

fn json(v: impl Serialize) -> Result<Answer> {
    Ok(Answer::Json(serde_json::to_value(v)?))
}

fn reply(id: u32, answer: Result<Answer>) {
    match answer {
        Ok(Answer::Json(v)) => web_host::tell(&json!({ "type": "reply", "id": id, "ok": v })),
        Ok(Answer::Bytes(b)) => web_host::tell_bytes(id, &b),
        Err(e) => web_host::tell(&json!({ "type": "reply", "id": id, "error": format!("{e:#}") })),
    }
}

#[derive(Serialize)]
struct Emitted {
    r#type: &'static str,
    event: Event,
}

pub fn run() -> Result<()> {
    let _ = std::fs::remove_dir_all(EXCHANGE);
    std::fs::create_dir_all(EXCHANGE)?;
    let paths = Paths { data: "/data".into(), music: "/data/music".into() };
    let session = Session::open(paths, |event| web_host::tell(&Emitted { r#type: "event", event }))?;

    let (jobs, waiting) = mpsc::channel::<(u32, String, Args)>();
    let waiting = Arc::new(Mutex::new(waiting));
    for _ in 0..DISK_THREADS {
        let (s, waiting) = (session.clone(), waiting.clone());
        std::thread::Builder::new().name("command".into()).spawn(move || {
            loop {
                let next = waiting.lock().unwrap_or_else(|e| e.into_inner()).recv();
                let Ok((id, cmd, args)) = next else { return };
                reply(id, slow(&s, &cmd, args));
            }
        })?;
    }
    web_host::tell(&json!({ "type": "ready" }));

    loop {
        let message = match serde_json::from_slice(&web_host::receive()) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("The page sent something unknown: {e}");
                continue;
            }
        };
        match message {
            Message::Midi { port, bytes } => midi::receive(&port, &bytes),
            Message::MidiPorts { ports } => midi::plugged(ports),
            Message::AudioLost => engine::output::lost(),
            Message::AudioThread { id, tls } => reply(id, json(crate::audio::thread_memory(tls))),
            Message::Invoke { id, cmd, mut args } => match quick(&session, &cmd, &mut args) {
                Some(r) => reply(id, r),
                None => jobs.send((id, cmd, args)).map_err(|_| anyhow!("the command threads are gone"))?,
            },
        }
    }
}

/// Commands that never wait. `None` if it is not one of these.
fn quick(s: &Session, cmd: &str, a: &mut Args) -> Option<Result<Answer>> {
    let run = || -> Result<Option<Answer>> {
        let done = match cmd {
            "act" => {
                let input = match (a.get("value")?, a.get("release")?) {
                    (Some(v), _) => midi::Input::Absolute(v),
                    (None::<f32>, Some(true)) => midi::Input::Release,
                    _ => midi::Input::Press,
                };
                s.act(&a.get::<String>("action")?, input);
                json(())?
            }
            "seek" => json(s.seek(a.get("deck")?, a.get("seconds")?))?,
            "load" => json(s.load(a.get("deck")?, a.get("id")?))?,
            "preview" => json(s.preview(a.get("id")?, a.get("at")?, a.get("replace")?))?,
            "select" => json(s.set_selected(a.get("id")?))?,
            "waveform" => Answer::Bytes(s.waveform(a.get("deck")?)),
            "rename_cue" => json(s.rename_cue(a.get("deck")?, a.get("n")?, &a.get::<String>("label")?))?,
            "calibration_tap" => json(s.calibration_tap(a.get("reset")?)?)?,
            "midi_learn" => json(s.midi_learn(a.get("action")?))?,
            "cancel_export" => json(s.cancel_export())?,
            _ => return Ok(None),
        };
        Ok(Some(done))
    };
    let mut run = run;
    run().transpose()
}

fn slow(s: &Session, cmd: &str, mut a: Args) -> Result<Answer> {
    let l = s.library();
    match cmd {
        "connect" => json(s.snapshot()),
        "start_audio" => json(s.start_audio()),
        "artwork" => Ok(Answer::Bytes(l.artwork(a.get("id")?).unwrap_or_default())),
        "outlines" => {
            let (ids, steps): (Vec<i64>, usize) = (a.get("ids")?, a.get("steps")?);
            Ok(Answer::Bytes(ids.into_iter().flat_map(|id| s.outline(id, steps)).collect()))
        }
        "edit_grid" => json(s.edit_grid(a.get("deck")?, a.get("edit")?)?),
        "set_track_meter" => json(s.set_track_meter(a.get("id")?, a.get("meter")?)?),
        "set_track_bpm" => json(s.set_track_bpm(a.get("id")?, a.get("bpm")?)?),
        "query" => json(l.query(&a.get("q")?)?),
        "items" => json(l.items(&a.get("q")?)?),
        "move_in_list" => {
            let (tags, lines): (Vec<i64>, Vec<i64>) = (a.get("tags")?, a.get("lines")?);
            json(l.move_in_list(&a.get("view")?, &tags, &lines, a.get("to")?)?)
        }
        "tags" => json(l.tags()?),
        "common_tags" => json(l.common_tags(&a.get::<Vec<i64>>("tracks")?)?),
        "edit_tag" => json(s.edit_tag(a.get("edit")?)?),
        "playlists" => json(l.playlists()?),
        "edit_playlist" => json(s.edit_playlist(a.get("edit")?)?),
        "playlist_folders" => json(l.playlist_folders()?),
        "edit_playlist_folder" => json(s.edit_playlist_folder(a.get("edit")?)?),
        "subfolders" => {
            let paths: Vec<PathBuf> = a.get("paths")?;
            json(paths.iter().map(|p| l.subfolders(p)).collect::<Result<Vec<_>>>()?)
        }
        "folders" => json(l.folders()?),
        "add_folder" => json(s.add_folder(&a.get::<PathBuf>("path")?)?),
        "remove_folder" => json(s.remove_folder(&a.get::<PathBuf>("path")?)?),
        "opened" => opened(s, &a.get::<PathBuf>("path")?),
        "set_settings" => json(s.set_settings(a.get("settings")?)?),
        "audio_devices" => json(s.audio_devices()),
        "midi_import" => {
            // Only the ending of the name matters, and the name comes from the user's disk.
            let name: String = a.get("name")?;
            let xml = !name.to_lowercase().ends_with(".toml");
            let file = Path::new(EXCHANGE).join(if xml { "mapping.xml" } else { "mapping.toml" });
            std::fs::write(&file, a.get::<String>("text")?)?;
            json(s.midi_import(&a.get::<String>("port")?, &file)?)
        }
        "export" => json(s.export(a.get("root")?, a.get("playlists")?, a.get("options")?)?),
        "save_table" => {
            let (format, table): (TableFormat, Table) = (a.get("format")?, a.get("table")?);
            let file = Path::new(EXCHANGE).join(format!("table.{}", format.extension()));
            table.save(&file, format)?;
            json(file)
        }
        _ => Err(anyhow!("\"{cmd}\" does not work in a browser")),
    }
}

/// The user opened a stick or folder. A Rekordbox library is found by itself; without one
/// the music in the folder is added.
fn opened(s: &Session, path: &Path) -> Result<Answer> {
    let has_library = rekordbox_there(path);
    let known = s.library().folders()?.iter().any(|f| f == path);
    match (has_library, known) {
        (true, _) => {}
        (false, true) => s.rescan(),
        (false, false) => s.add_folder(path)?,
    }
    json(has_library)
}

fn rekordbox_there(root: &Path) -> bool {
    ["export.pdb", "exportLibrary.db"].iter().any(|f| root.join("PIONEER/rekordbox").join(f).exists())
}
