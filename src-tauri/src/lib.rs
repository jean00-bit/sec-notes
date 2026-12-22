pub mod app;
mod placement;
#[cfg(windows)]
mod hotkeys;
pub mod crypto;
pub mod hypr;
pub mod local;
pub mod note;
pub mod sanitize;
pub mod store;
pub mod theme;
pub mod vault;
#[cfg(windows)]
mod windows;

use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{App, Manager};

fn install_tray(app: &App) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "tray-open", "Abrir Sec Notes", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "tray-quit", "Sair", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;

    TrayIconBuilder::with_id("sec-notes")
        .icon(tauri::include_image!("icons/tray.png"))
        .menu(&menu)
        .tooltip("Sec Notes")
        .on_menu_event(|app, event| match event.id().as_ref() {
            "tray-open" => app::on_second_instance(app),
            "tray-quit" => {
                // Normal close requests give the editors a chance to save pending changes.
                for window in app.webview_windows().values() {
                    let _ = window.close();
                }
            }
            _ => {}
        })
        .build(app)?;
    Ok(())
}

pub fn run() {
    let shared = app::Shared::init();
    tauri::Builder::default()
        // Must be the first plugin registered.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            match argv.get(1).map(String::as_str) {
                Some("--nova") => app::shortcut(app, "nova"),
                Some("--bloquear") => app::shortcut(app, "bloquear"),
                _ => app::on_second_instance(app),
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .manage(shared)
        .invoke_handler(tauri::generate_handler![
            app::estado_inicial,
            app::escolher_pasta,
            app::criar_cofre,
            app::desbloquear,
            app::listar,
            app::ler_nota,
            app::salvar_nota,
            app::nova_nota,
            app::abrir_nota,
            app::excluir_nota,
            app::preferencias,
            app::configurar,
            app::fixar_nota,
            app::guardar_posicao,
            app::gerenciar_janelas,
            app::abrir_lista,
            app::bloquear,
            theme::tema,
        ])
        .on_window_event(app::on_window_event)
        .setup(|app| {
            app::init_data_dir(app.handle());
            #[cfg(windows)]
            app::start_shortcuts(app.handle());
            #[cfg(not(windows))]
            theme::spawn_watch(app.handle().clone());
            app::open_unlock(app.handle()).map_err(std::io::Error::other)?;
            if let Err(error) = install_tray(app) {
                eprintln!("sec-notes: não foi possível criar o ícone da bandeja ({error})");
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("erro ao iniciar o aplicativo")
        .run(app::on_run_event);
}
