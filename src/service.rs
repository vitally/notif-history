//! The long-running background service: an in-memory history, a session-bus monitor, the
//! control socket and a windowless Rune app whose window is opened on demand.

use std::sync::{Arc, Mutex};

use rune::App;

use crate::history::History;
use crate::ipc;
use crate::monitor;
use crate::ui::{self, Ui};

pub fn run() -> Result<(), String> {
    let path = ipc::socket_path();
    let history = Arc::new(Mutex::new(History::new()));

    let init_history = history.clone();
    let app = App::new(ui::spec())
        .window_options(ui::window_options())
        .float_on_open()
        .windowless()
        .keep_running()
        .on_close(ui::on_close)
        .init(move || Ui::service(init_history));
    let handle = app.handle();

    let server_handle = handle.clone();
    let server_history = history.clone();
    let server_path = path.clone();
    let _ipc = ipc::spawn_server(server_handle, server_history, server_path)
        .map_err(|e| format!("cannot listen on {}: {e}", path.display()))?;

    let wake_handle = handle.clone();
    let wake: monitor::Wake = Box::new(move || {
        wake_handle.update(|ui, _| ui.reload_from_history());
    });
    monitor::spawn(history.clone(), wake);

    let result = app.try_run();
    let _ = std::fs::remove_file(&path);
    result
}
