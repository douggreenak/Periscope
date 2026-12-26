//! Offers newer releases and installs them over this copy.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use adw::prelude::*;
use gtk::{gio, glib};
use periscope_core::{check_for_update, download_update, Package, Update};

use crate::window::Viewer;

pub const VERSION: &str = match option_env!("PERISCOPE_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

/// Automatic checks are at least this far apart.
const BETWEEN_CHECKS: i64 = 20 * 60 * 60;
/// Seconds between looks at whether one is due.
const LOOK_AGAIN: u32 = 60 * 60;

/// How this copy was installed, and so how to replace it.
#[derive(Clone)]
enum Install {
    Deb,
    /// Unpacked from the tar.gz into a folder of the user's own.
    Folder(PathBuf),
}

impl Install {
    fn find(exe: &Path) -> Option<Install> {
        if exe == Path::new("/usr/bin/periscope") {
            let owned = Command::new("dpkg-query")
                .arg("-S")
                .arg(exe)
                .output()
                .is_ok_and(|o| o.status.success());
            return owned.then_some(Install::Deb);
        }
        // PREFIX/bin/periscope, with PREFIX ours to write to.
        let bin = exe.parent().filter(|p| p.ends_with("bin"))?;
        let prefix = bin.parent()?;
        let probe = bin.join(".periscope-write-test");
        std::fs::File::create(&probe).ok()?;
        let _ = std::fs::remove_file(probe);
        Some(Install::Folder(prefix.to_path_buf()))
    }

    fn package(&self) -> Package {
        match self {
            Install::Deb => Package::Deb,
            Install::Folder(_) => Package::LinuxTar,
        }
    }

    /// Puts the downloaded file in place of this copy. Blocks.
    fn apply(&self, file: &Path) -> Result<(), String> {
        let mut command = match self {
            // The system asks for the password itself.
            Install::Deb => {
                let mut c = Command::new("pkexec");
                c.args(["apt-get", "install", "-y"]).arg(file);
                c
            }
            Install::Folder(prefix) => {
                let mut c = Command::new("tar");
                c.arg("-xzf").arg(file).arg("-C").arg(prefix);
                // tar replaces files rather than writing into them, so the running
                // program is no obstacle.
                c.arg("--no-overwrite-dir");
                // A menu entry already there may hold this folder's full path.
                let entry = format!("share/applications/{}.desktop", crate::APP_ID);
                if prefix.join(&entry).exists() {
                    c.arg(format!("--exclude=./{entry}"));
                }
                c
            }
        };
        let output = command
            .output()
            .map_err(|e| format!("could not start the installer: {e}"))?;
        match output.status.code() {
            Some(0) => Ok(()),
            // pkexec: the password prompt was dismissed or refused.
            Some(126 | 127) if matches!(self, Install::Deb) => Err("cancelled".to_string()),
            _ => Err(String::from_utf8_lossy(&output.stderr)
                .lines()
                .next()
                .unwrap_or("the installer failed")
                .to_string()),
        }
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// The daily check, a moment after start so it cannot slow the first picture,
/// and again each hour for a window that is left open.
pub fn check_soon(viewer: &Rc<Viewer>) {
    let weak = Rc::downgrade(viewer);
    glib::timeout_add_local_once(Duration::from_secs(3), move || {
        if let Some(v) = weak.upgrade() {
            check_if_due(&v);
        }
    });
    let weak = Rc::downgrade(viewer);
    glib::timeout_add_seconds_local(LOOK_AGAIN, move || match weak.upgrade() {
        Some(v) => {
            check_if_due(&v);
            glib::ControlFlow::Continue
        }
        None => glib::ControlFlow::Break,
    });
}

fn check_if_due(viewer: &Rc<Viewer>) {
    let (on, checked) = {
        let s = viewer.settings.borrow();
        (s.auto_update, s.checked)
    };
    if on && now() - checked >= BETWEEN_CHECKS && !viewer.busy_showing() {
        check(viewer, false);
    }
}

/// Looks for a newer release. `asked` is true when the user chose to, and so
/// wants to hear the answer whatever it is.
pub fn check(viewer: &Rc<Viewer>, asked: bool) {
    let install = std::env::current_exe()
        .ok()
        .and_then(|exe| Some((Install::find(&exe)?, exe)));
    let Some((install, exe)) = install else {
        if asked {
            tell(
                viewer,
                "Cannot Update This Copy",
                "Periscope can update itself when installed from the .deb, or unpacked \
                 from the .tar.gz into a folder you can write to.",
            );
        }
        return;
    };
    let viewer = Rc::downgrade(viewer);
    let package = install.package();
    glib::spawn_future_local(async move {
        let found = gio::spawn_blocking(move || check_for_update(VERSION, package)).await;
        let Some(v) = viewer.upgrade() else {
            return;
        };
        let Ok(found) = found else {
            return;
        };
        if found.is_ok() {
            v.settings.borrow_mut().checked = now();
            v.save_settings();
        }
        match found {
            Ok(Some(update)) => offer(&v, update, install, exe),
            Ok(None) if asked => tell(
                &v,
                "Periscope Is Up to Date",
                &format!("Version {VERSION} is the newest."),
            ),
            Err(e) if asked => tell(&v, "Could Not Check for Updates", &e),
            _ => {}
        }
    });
}

fn tell(viewer: &Viewer, title: &str, message: &str) {
    let dialog = adw::AlertDialog::new(Some(title), Some(message));
    dialog.add_response("close", "Close");
    dialog.present(Some(&viewer.window));
}

fn offer(viewer: &Rc<Viewer>, update: Update, install: Install, exe: PathBuf) {
    // One question at a time.
    if viewer.window.visible_dialog().is_some() {
        return;
    }
    let dialog = adw::AlertDialog::new(
        Some(&format!("Periscope {} Is Available", update.version)),
        Some(&format!(
            "You have {VERSION}. The download is {} MB, and Periscope restarts when it is done.",
            update.size.div_ceil(1_000_000)
        )),
    );
    dialog.add_response("later", "Later");
    dialog.add_response("update", "Update");
    dialog.set_response_appearance("update", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("update"));
    dialog.set_close_response("later");
    let weak = Rc::downgrade(viewer);
    dialog.connect_response(Some("update"), move |_, _| {
        if let Some(v) = weak.upgrade() {
            run(&v, update.clone(), install.clone(), exe.clone());
        }
    });
    dialog.present(Some(&viewer.window));
}

/// Downloads, installs and restarts, showing how far it has got.
fn run(viewer: &Rc<Viewer>, update: Update, install: Install, exe: PathBuf) {
    let bar = gtk::ProgressBar::new();
    let dialog = adw::AlertDialog::new(Some("Updating Periscope"), Some("Downloading…"));
    dialog.set_extra_child(Some(&bar));
    dialog.add_response("cancel", "Cancel");
    dialog.set_close_response("cancel");

    let done = Arc::new(AtomicU64::new(0));
    let cancelled = Arc::new(AtomicBool::new(false));
    let stop = cancelled.clone();
    dialog.connect_response(Some("cancel"), move |_, _| {
        stop.store(true, Ordering::Relaxed);
    });
    dialog.present(Some(&viewer.window));

    let total = update.size.max(1);
    let (seen, shown) = (done.clone(), bar.clone());
    let ticker = glib::timeout_add_local(Duration::from_millis(150), move || {
        shown.set_fraction(seen.load(Ordering::Relaxed) as f64 / total as f64);
        glib::ControlFlow::Continue
    });

    let viewer = Rc::downgrade(viewer);
    glib::spawn_future_local(async move {
        let folder = glib::user_cache_dir().join("periscope").join("updates");
        let stop = cancelled.clone();
        let file = gio::spawn_blocking(move || {
            download_update(&update, &folder, &mut |bytes, _| {
                done.store(bytes, Ordering::Relaxed);
                !stop.load(Ordering::Relaxed)
            })
        })
        .await
        .unwrap_or_else(|_| Err("the download crashed".to_string()));
        ticker.remove();
        bar.set_fraction(1.0);

        let result = match file {
            Ok(file) if !cancelled.load(Ordering::Relaxed) => {
                dialog.set_body("Installing…");
                // Stopping half way would leave a broken copy.
                dialog.set_response_enabled("cancel", false);
                dialog.set_can_close(false);
                gio::spawn_blocking(move || install.apply(&file))
                    .await
                    .unwrap_or_else(|_| Err("the installer crashed".to_string()))
            }
            Ok(_) => Err("cancelled".to_string()),
            Err(e) => Err(e),
        };
        dialog.force_close();
        let Some(v) = viewer.upgrade() else {
            return;
        };
        match result {
            Ok(()) => restart(&v, &exe),
            Err(e) if e == "cancelled" => {}
            Err(e) => tell(&v, "The Update Failed", &e),
        }
    });
}

/// Starts the new copy once this one has gone, on the same file.
fn restart(viewer: &Viewer, exe: &Path) {
    use std::os::unix::process::CommandExt;

    let mut command = Command::new("sh");
    command
        .args([
            "-c",
            r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done; shift; exec "$@""#,
            "sh",
        ])
        .arg(std::process::id().to_string())
        .arg(exe)
        .process_group(0);
    if let Some(file) = viewer.current() {
        command.arg(file);
    }
    if command.spawn().is_err() {
        tell(
            viewer,
            "Updated",
            "Close and reopen Periscope to use the new version.",
        );
        return;
    }
    viewer.save_settings();
    viewer.window.close();
}
