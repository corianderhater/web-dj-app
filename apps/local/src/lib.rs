//! The app: a window around the UI, and commands that pass everything on to the
//! session. Runs on the desktop and on iOS.

use session::{Event, GridEdit, Paths, Session, Settings, Snapshot, Table, TableFormat};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::ipc::{Channel, Response};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;

type Listener = Arc<Mutex<Option<Channel<Event>>>>;
type Reply<T> = Result<T, String>;

fn text(e: impl std::fmt::Display) -> String {
    format!("{e:#}")
}

/// Runs work that may wait for a disk away from the window's thread.
async fn off_thread<T: Send + 'static>(s: &Session, f: impl FnOnce(Session) -> Reply<T> + Send + 'static) -> Reply<T> {
    let s = s.clone();
    tauri::async_runtime::spawn_blocking(move || f(s)).await.map_err(text)?
}

#[tauri::command]
fn connect(channel: Channel<Event>, listener: State<Listener>, s: State<Session>) -> Snapshot {
    *listener.lock().unwrap_or_else(|e| e.into_inner()) = Some(channel);
    s.snapshot()
}

/// `value`: "press", "release" or a number for faders and knobs.
#[tauri::command]
fn act(action: &str, value: Option<f32>, release: Option<bool>, s: State<Session>) {
    let input = match (value, release) {
        (Some(v), _) => midi::Input::Absolute(v),
        (None, Some(true)) => midi::Input::Release,
        _ => midi::Input::Press,
    };
    s.act(action, input);
}

#[tauri::command]
fn seek(deck: usize, seconds: f64, s: State<Session>) {
    s.seek(deck, seconds);
}

#[tauri::command]
fn load(deck: usize, id: i64, s: State<Session>) {
    s.load(deck, id);
}

/// Plays a track for listening while browsing. `at`: 0 is the start, 1 the end.
#[tauri::command]
fn preview(id: i64, at: Option<f64>, replace: bool, s: State<Session>) -> bool {
    s.preview(id, at, replace)
}

/// The cover as an image file, or nothing.
#[tauri::command]
async fn artwork(id: i64, s: State<'_, Session>) -> Reply<Response> {
    off_thread(&s, move |s| Ok(Response::new(s.library().artwork(id).unwrap_or_default()))).await
}

/// `steps` heights for each track, one after the other.
#[tauri::command]
async fn outlines(ids: Vec<i64>, steps: usize, s: State<'_, Session>) -> Reply<Response> {
    let steps = steps.min(2000);
    off_thread(&s, move |s| Ok(Response::new(ids.iter().take(200).flat_map(|&id| s.outline(id, steps)).collect::<Vec<u8>>()))).await
}

#[tauri::command]
fn select(id: Option<i64>, s: State<Session>) {
    s.set_selected(id);
}

#[tauri::command]
fn waveform(deck: usize, s: State<Session>) -> Response {
    Response::new(s.waveform(deck))
}

#[tauri::command]
async fn edit_grid(deck: usize, edit: GridEdit, s: State<'_, Session>) -> Reply<()> {
    off_thread(&s, move |s| s.edit_grid(deck, edit).map_err(text)).await
}

#[tauri::command]
async fn set_track_meter(id: i64, meter: core_model::Meter, s: State<'_, Session>) -> Reply<()> {
    off_thread(&s, move |s| s.set_track_meter(id, meter).map_err(text)).await
}

#[tauri::command]
fn rename_cue(deck: usize, n: u8, label: &str, s: State<Session>) {
    s.rename_cue(deck, n, label);
}

#[tauri::command]
async fn query(q: library::Query, s: State<'_, Session>) -> Reply<library::Page> {
    off_thread(&s, move |s| s.library().query(&q).map_err(text)).await
}

#[tauri::command]
async fn items(q: library::Query, s: State<'_, Session>) -> Reply<Vec<library::Item>> {
    off_thread(&s, move |s| s.library().items(&q).map_err(text)).await
}

#[tauri::command]
async fn tags(s: State<'_, Session>) -> Reply<Vec<library::TagInfo>> {
    off_thread(&s, |s| s.library().tags().map_err(text)).await
}

#[tauri::command]
async fn common_tags(tracks: Vec<i64>, s: State<'_, Session>) -> Reply<Vec<i64>> {
    off_thread(&s, move |s| s.library().common_tags(&tracks).map_err(text)).await
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case", tag = "op")]
enum TagEdit {
    Create { name: String, tracks: Vec<i64> },
    Rename { id: i64, name: String },
    Delete { id: i64 },
    Set { id: i64, tracks: Vec<i64>, on: bool },
}

#[tauri::command]
async fn edit_tag(edit: TagEdit, s: State<'_, Session>) -> Reply<()> {
    off_thread(&s, move |s| {
        let l = s.library();
        match edit {
            TagEdit::Create { name, tracks } => l.create_tag(&name).and_then(|id| l.set_tag(id, &tracks, true)),
            TagEdit::Rename { id, name } => l.rename_tag(id, &name),
            TagEdit::Delete { id } => l.delete_tag(id),
            TagEdit::Set { id, tracks, on } => l.set_tag(id, &tracks, on),
        }
        .map_err(text)
    })
    .await
}

#[tauri::command]
async fn playlists(s: State<'_, Session>) -> Reply<Vec<library::PlaylistInfo>> {
    off_thread(&s, |s| s.library().playlists().map_err(text)).await
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case", tag = "op")]
enum PlaylistEdit {
    Create { name: String, tracks: Vec<i64>, folder: Option<i64> },
    Place { id: i64, folder: Option<i64> },
    Rename { id: i64, name: String },
    Delete { id: i64 },
    Add { id: i64, tracks: Vec<i64> },
    Remove { id: i64, entries: Vec<i64> },
    Move { id: i64, entries: Vec<i64>, before: Option<i64> },
}

#[tauri::command]
async fn edit_playlist(edit: PlaylistEdit, s: State<'_, Session>) -> Reply<Option<i64>> {
    off_thread(&s, move |s| apply(s.library(), edit)).await
}

fn apply(l: &library::Library, edit: PlaylistEdit) -> Reply<Option<i64>> {
    let mut made = None;
    match edit {
        PlaylistEdit::Create { name, tracks, folder } => l.create_playlist_with(&name, &tracks).and_then(|id| {
            made = Some(id);
            l.move_playlist(id, folder)
        }),
        PlaylistEdit::Place { id, folder } => l.move_playlist(id, folder),
        PlaylistEdit::Rename { id, name } => l.rename_playlist(id, &name),
        PlaylistEdit::Delete { id } => l.delete_playlist(id),
        PlaylistEdit::Add { id, tracks } => l.add_to_playlist(id, &tracks),
        PlaylistEdit::Remove { id, entries } => l.remove_from_playlist(id, &entries),
        PlaylistEdit::Move { id, entries, before } => l.move_in_playlist(id, &entries, before),
    }
    .map_err(text)?;
    Ok(made)
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case", tag = "op")]
enum FolderEdit {
    Create { name: String, folder: Option<i64> },
    Rename { id: i64, name: String },
    Delete { id: i64 },
    Place { id: i64, folder: Option<i64> },
}

#[tauri::command]
async fn playlist_folders(s: State<'_, Session>) -> Reply<Vec<library::PlaylistFolder>> {
    off_thread(&s, |s| s.library().playlist_folders().map_err(text)).await
}

#[tauri::command]
async fn edit_playlist_folder(edit: FolderEdit, s: State<'_, Session>) -> Reply<()> {
    off_thread(&s, move |s| {
        let l = s.library();
        match edit {
            FolderEdit::Create { name, folder } => l.create_playlist_folder(&name, folder).map(drop),
            FolderEdit::Rename { id, name } => l.rename_playlist_folder(id, &name),
            FolderEdit::Delete { id } => l.delete_playlist_folder(id),
            FolderEdit::Place { id, folder } => l.move_playlist_folder(id, folder),
        }
        .map_err(text)
    })
    .await
}

/// The folders on the disk below each of `paths`.
#[tauri::command]
async fn subfolders(paths: Vec<PathBuf>, s: State<'_, Session>) -> Reply<Vec<Vec<String>>> {
    off_thread(&s, move |s| paths.iter().map(|p| s.library().subfolders(p).map_err(text)).collect()).await
}

#[tauri::command]
async fn folders(s: State<'_, Session>) -> Reply<Vec<PathBuf>> {
    off_thread(&s, |s| s.library().folders().map_err(text)).await
}

#[cfg(desktop)]
#[tauri::command]
async fn pick_folder(app: AppHandle) -> Reply<Option<PathBuf>> {
    tauri::async_runtime::spawn_blocking(move || app.dialog().file().blocking_pick_folder().and_then(|p| p.into_path().ok()))
        .await
        .map_err(text)
}

/// An iOS app sees only its own folder, which the Files app shows to the user.
#[cfg(mobile)]
#[tauri::command]
async fn pick_folder() -> Reply<Option<PathBuf>> {
    Err("In the Files app, copy music into Offline DJ, then Music. It appears here by itself.".into())
}

#[tauri::command]
async fn add_folder(path: PathBuf, s: State<'_, Session>) -> Reply<()> {
    off_thread(&s, move |s| s.add_folder(&path).map_err(text)).await
}

#[tauri::command]
async fn remove_folder(path: PathBuf, s: State<'_, Session>) -> Reply<()> {
    off_thread(&s, move |s| s.remove_folder(&path).map_err(text)).await
}

#[tauri::command]
async fn set_settings(settings: Settings, s: State<'_, Session>) -> Reply<()> {
    off_thread(&s, move |s| s.set_settings(settings).map_err(text)).await
}

#[tauri::command]
async fn audio_devices(s: State<'_, Session>) -> Reply<Vec<engine::output::DeviceInfo>> {
    off_thread(&s, |s| Ok(s.audio_devices())).await
}

#[tauri::command]
async fn soulseek_connect(username: String, password: Option<String>, remember: bool, s: State<'_, Session>) -> Reply<()> {
    off_thread(&s, move |s| s.soulseek_connect(&username, password, remember).map_err(text)).await
}

#[tauri::command]
async fn soulseek_disconnect(forget: bool, s: State<'_, Session>) -> Reply<()> {
    off_thread(&s, move |s| {
        if forget {
            return s.soulseek_sign_out().map_err(text);
        }
        s.soulseek_disconnect();
        Ok(())
    })
    .await
}

#[tauri::command]
async fn soulseek_search(query: String, s: State<'_, Session>) -> Reply<()> {
    off_thread(&s, move |s| s.soulseek_search(&query).map_err(text)).await
}

#[tauri::command]
async fn soulseek_download(user: String, path: String, size: u64, s: State<'_, Session>) -> Reply<()> {
    off_thread(&s, move |s| s.soulseek_download(&user, &path, size).map_err(text)).await
}

#[tauri::command]
async fn soulseek_retry(id: u64, s: State<'_, Session>) -> Reply<()> {
    off_thread(&s, move |s| {
        s.soulseek_retry(id);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn soulseek_remove(id: u64, s: State<'_, Session>) -> Reply<()> {
    off_thread(&s, move |s| {
        s.soulseek_remove(id);
        Ok(())
    })
    .await
}

#[tauri::command]
fn calibration_tap(reset: bool, s: State<Session>) -> Reply<Option<f32>> {
    s.calibration_tap(reset).map_err(text)
}

#[tauri::command]
fn midi_learn(action: Option<String>, s: State<Session>) {
    s.midi_learn(action);
}

/// Asks for a mapping file. Returns the controls that could not be converted.
#[tauri::command]
async fn midi_import(port: String, app: AppHandle, s: State<'_, Session>) -> Reply<Option<Vec<String>>> {
    off_thread(&s, move |s| {
        let file = app.dialog().file().add_filter("Controller mapping", &["toml", "xml"]).blocking_pick_file();
        let Some(file) = file.and_then(|f| f.into_path().ok()) else { return Ok(None) };
        s.midi_import(&port, &file).map(Some).map_err(text)
    })
    .await
}

#[tauri::command]
fn export(root: PathBuf, playlists: Vec<i64>, options: cdj_export::ExportOptions, s: State<Session>) -> Reply<()> {
    s.export(root, playlists, options).map_err(text)
}

/// A new folder to export to where there are no sticks. It is outside the music folder,
/// so that the copies do not show up in the library.
#[cfg(mobile)]
#[tauri::command]
fn export_folder(app: AppHandle) -> Reply<PathBuf> {
    let name = chrono::Local::now().format("USB %Y-%m-%d %H%M%S").to_string();
    let dir = app.path().document_dir().map_err(text)?.join("Exports").join(name);
    std::fs::create_dir_all(&dir).map_err(text)?;
    Ok(dir)
}

#[cfg(desktop)]
#[tauri::command]
fn export_folder() -> Reply<PathBuf> {
    Err("Choose a USB stick to export to.".into())
}

#[tauri::command]
fn cancel_export(s: State<Session>) {
    s.cancel_export();
}

/// Asks where to save a playlist. Returns the file, or nothing if the user cancelled.
#[tauri::command]
async fn save_table(name: String, dir: PathBuf, format: TableFormat, table: Table, app: AppHandle, s: State<'_, Session>) -> Reply<Option<PathBuf>> {
    off_thread(&s, move |_| {
        let ext = format.extension();
        let mut ask = app.dialog().file().add_filter(format.name(), &[ext]).set_file_name(format!("{name}.{ext}"));
        // The stick with the recording may be gone.
        if dir.is_dir() {
            ask = ask.set_directory(&dir);
        }
        let Some(file) = ask.blocking_save_file().and_then(|f| f.into_path().ok()) else { return Ok(None) };
        table.save(&file, format).map_err(text)?;
        Ok(Some(file))
    })
    .await
}

/// Keeps the screen on while a deck plays.
#[cfg(desktop)]
fn stay_awake(_: AppHandle, playing: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let mut lock = None;
        loop {
            if !playing.load(Relaxed) {
                lock = None;
            } else if lock.is_none() {
                lock = keepawake::Builder::default()
                    .display(true)
                    .idle(true)
                    .reason("Playing music")
                    .app_name("Offline DJ")
                    .app_reverse_domain("org.offlinedj.desktop")
                    .create()
                    .ok();
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}

/// Keeps the screen on while a deck plays.
#[cfg(target_os = "ios")]
fn stay_awake(app: AppHandle, playing: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let mut on = false;
        loop {
            let now = playing.load(Relaxed);
            if now != on {
                on = now;
                let _ = app.run_on_main_thread(move || {
                    if let Some(main) = objc2::MainThreadMarker::new() {
                        objc2_ui_kit::UIApplication::sharedApplication(main).setIdleTimerDisabled(now);
                    }
                });
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}

/// Uses one folder for music. iOS moves it when the app is installed again, and the
/// library has to follow or it would lose its playlists.
#[cfg(target_os = "ios")]
fn adopt_music(paths: &Paths) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(&paths.music)?;
    let library = library::Library::open(&paths.data.join("library.db"))?;
    for old in library.folders()? {
        if old != paths.music && old.ends_with("Documents/Music") {
            library.move_folder(&old, &paths.music)?;
        }
    }
    library.add_folder(&paths.music)?;
    Ok(())
}

#[cfg(desktop)]
fn quit(app: &AppHandle) {
    let app = app.clone();
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
    // Converting a long recording takes a while; the window must not look frozen.
    std::thread::spawn(move || {
        app.state::<Session>().close();
        app.exit(0);
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let listener = Listener::default();
    let playing = Arc::new(AtomicBool::new(false));
    let (l, p) = (listener.clone(), playing.clone());
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(listener)
        .setup(move |app| {
            // A separate data folder lets a test copy run beside the real library.
            let data = std::env::var_os("OFFLINE_DJ_DATA").map(PathBuf::from);
            let paths = Paths {
                data: data.clone().map_or_else(|| app.path().app_data_dir(), Ok)?,
                #[cfg(desktop)]
                music: data.map_or_else(|| app.path().audio_dir(), Ok)?,
                #[cfg(mobile)]
                music: app.path().document_dir()?.join("Music"),
            };
            #[cfg(target_os = "ios")]
            adopt_music(&paths)?;
            let session = Session::open(paths, move |e| {
                if let Event::Frame(f) = &e {
                    p.store(f.decks.iter().any(|d| d.playing), Relaxed);
                }
                if let Some(c) = &*l.lock().unwrap_or_else(|e| e.into_inner()) {
                    let _ = c.send(e);
                }
            })?;
            app.manage(session.clone());
            std::thread::spawn(move || session.start_audio());
            stay_awake(app.handle().clone(), playing);
            Ok(())
        });
    #[cfg(desktop)]
    let builder = builder.on_window_event(|w, e| {
            use tauri_plugin_dialog::MessageDialogButtons;
            let tauri::WindowEvent::CloseRequested { api, .. } = e else { return };
            api.prevent_close();
            let app = w.app_handle().clone();
            let shot = app.state::<Session>().snapshot();
            let busy = shot.recording.is_some() || app.state::<Session>().playing();
            if !busy {
                return quit(&app);
            }
            let msg = if shot.recording.is_some() { "A recording is running. Stop it and quit?" } else { "Music is playing. Quit?" };
            let again = app.clone();
            app.dialog()
                .message(msg)
                .title("Offline DJ")
                .buttons(MessageDialogButtons::OkCancelCustom("Quit".into(), "Keep playing".into()))
                .show(move |yes| {
                    if yes {
                        quit(&again);
                    }
                });
        });
    let built = builder
        .invoke_handler(tauri::generate_handler![
            connect, act, seek, load, preview, artwork, outlines, select, waveform, edit_grid, set_track_meter, rename_cue, query, items, playlists, edit_playlist, playlist_folders, edit_playlist_folder, subfolders,
            tags, common_tags, edit_tag, folders, pick_folder, add_folder, remove_folder, set_settings, audio_devices, calibration_tap, midi_learn, midi_import,
            export, export_folder, cancel_export, save_table, soulseek_connect, soulseek_disconnect, soulseek_search, soulseek_download, soulseek_retry,
            soulseek_remove
        ])
        .run(tauri::generate_context!());
    if let Err(e) = built {
        eprintln!("Offline DJ could not start: {e:#}");
        std::process::exit(1);
    }
}
