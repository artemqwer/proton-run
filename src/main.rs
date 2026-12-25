use std::{
    env,
    ffi::{OsStr, OsString},
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

mod shortcuts;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const MIME_TYPES: &[&str] = &[
    "application/x-ms-dos-executable",
    "application/x-msdownload",
    "application/vnd.microsoft.portable-executable",
    "application/x-msi",
    "application/x-ms-shortcut",
];
const HELP: &str = "proton-run — Windows applications via Proton, without Steam

Usage:
  proton-run [run] FILE.exe|FILE.msi [APPLICATION_ARGS...]
  proton-run wait FILE.exe|FILE.msi [APPLICATION_ARGS...]
  proton-run doctor
  proton-run install-desktop
  proton-run sync-shortcuts
  proton-run shortcut PREFIX FILE.lnk

Default: launch in background; errors go to a log and desktop notification.
wait: stay attached and return the application's exit code.
install-desktop: install this binary and register EXE/MSI file associations.

Environment:
  PROTON_RUN_UMU       Path to umu-run (otherwise searched in PATH)
  PROTON_RUN_PREFIX    Absolute Wine prefix path (default: shared runner prefix)
  PROTON_RUN_GAME_FIXES Set to 1 to enable GE game fixes (may show wait dialogs)
  PROTON_RUN_NO_SYNC    Set to 1 to skip periodic shortcut import while waiting
  PROTONPATH          Proton version/path understood by umu (default: GE-Proton)
  XDG_DATA_HOME       Application data location
  XDG_STATE_HOME      Logs location

Only open Windows files you trust. A Wine prefix is NOT a sandbox.";

fn home() -> Result<PathBuf> {
    env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| "HOME must be an absolute path".into())
}

fn xdg(variable: &str, fallback: &str) -> Result<PathBuf> {
    match env::var_os(variable).map(PathBuf::from) {
        Some(path) if path.is_absolute() => Ok(path),
        _ => Ok(home()?.join(fallback)),
    }
}

fn data_dir() -> Result<PathBuf> {
    Ok(xdg("XDG_DATA_HOME", ".local/share")?.join("proton-run"))
}

pub(crate) fn executable(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn backend() -> Result<PathBuf> {
    if let Some(path) = env::var_os("PROTON_RUN_UMU") {
        let path = PathBuf::from(path);
        if executable(&path) {
            return Ok(fs::canonicalize(path)?);
        }
        return Err("PROTON_RUN_UMU does not point to an executable file".into());
    }
    for dir in env::split_paths(&env::var_os("PATH").unwrap_or_default()) {
        let path = dir.join("umu-run");
        if executable(&path) {
            return Ok(fs::canonicalize(path)?);
        }
    }
    Err("umu-run not found. Install umu-launcher, then run proton-run doctor.".into())
}

#[derive(Debug, PartialEq)]
enum Kind {
    Exe,
    Msi,
    Shortcut,
}

fn kind(path: &Path) -> Result<Kind> {
    match path
        .extension()
        .and_then(OsStr::to_str)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("exe") => Ok(Kind::Exe),
        Some("msi") => Ok(Kind::Msi),
        Some("lnk") => Ok(Kind::Shortcut),
        _ => Err("Expected a local .exe, .msi or .lnk file".into()),
    }
}

fn target(path: &OsStr) -> Result<PathBuf> {
    let path = fs::canonicalize(path).map_err(|error| {
        format!(
            "Cannot open Windows file {}: {error}",
            Path::new(path).display()
        )
    })?;
    if !path.is_file() {
        return Err("Target is not a regular file".into());
    }
    kind(&path)?;
    Ok(path)
}

fn prefix() -> Result<PathBuf> {
    let path = match env::var_os("PROTON_RUN_PREFIX") {
        Some(value) => PathBuf::from(value),
        None => data_dir()?.join("prefixes/default"),
    };
    if !path.is_absolute() {
        return Err("PROTON_RUN_PREFIX must be absolute".into());
    }
    Ok(path)
}

fn launch_command(
    umu: &Path,
    file: &Path,
    extra: &[OsString],
    prefix: &Path,
    _wait: bool,
) -> Result<Command> {
    let mut command = Command::new(umu);
    command
        .env("WINEPREFIX", prefix)
        .env("GAMEID", "umu-default")
        // umu uses a nonempty UMU_ZENITY in its download fallback logic;
        // remove it rather than setting it to "0".
        .env_remove("UMU_ZENITY")
        // GE's game-fix engine creates its own wait dialog. Ordinary desktop
        // apps do not need game-specific patches; allow explicit opt-in.
        .env(
            "PROTONFIXES_DISABLE",
            if env::var_os("PROTON_RUN_GAME_FIXES").as_deref() == Some(OsStr::new("1")) {
                "0"
            } else {
                "1"
            },
        )
        .env(
            "PROTONPATH",
            env::var_os("PROTONPATH").unwrap_or_else(|| "GE-Proton".into()),
        )
        .current_dir(file.parent().ok_or("File has no parent directory")?);
    match kind(file)? {
        Kind::Exe => {
            command.arg(file);
        }
        Kind::Shortcut => {
            // Pass the .lnk path directly; Proton/Wine opens it. Avoids
            // depending on start.exe being resolvable by umu.
            command.arg(file);
        }
        Kind::Msi => {
            // Wine's default Z: mapping exposes absolute Unix paths to msiexec.
            let unix = file.to_str().ok_or("MSI path must be valid UTF-8")?;
            command.args(["msiexec", "/i", &format!("Z:{}", unix.replace('/', "\\"))]);
        }
    }
    command.args(extra);
    Ok(command)
}

fn run_wait(file: &Path, extra: &[OsString], prefix: &Path) -> Result<i32> {
    let umu = backend()?;
    fs::create_dir_all(prefix)?;
    let mut child = launch_command(&umu, file, extra, prefix, true)?.spawn()?;
    let sync_disabled = env::var_os("PROTON_RUN_NO_SYNC").is_some();
    // First sync after a short delay so a shortcut created shortly after
    // launch is still picked up; subsequent syncs are spaced out to reduce
    // disk load on large prefixes.
    let mut next_sync = std::time::Instant::now() + std::time::Duration::from_secs(1);
    let mut last_sync_error = String::new();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        // Installers may launch a long-lived app before exiting. Do not wait
        // for that app (or every process in the Wine prefix) to import links.
        if !sync_disabled && std::time::Instant::now() >= next_sync {
            match shortcuts::sync(prefix) {
                Ok(_) => last_sync_error.clear(),
                Err(error) => {
                    let message = error.to_string();
                    if message != last_sync_error {
                        eprintln!("Warning: shortcut import failed: {message}");
                        last_sync_error = message;
                    }
                }
            }
            next_sync = std::time::Instant::now() + std::time::Duration::from_secs(10);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    // Import even after a nonzero exit: an installer may have partially succeeded.
    if let Err(error) = shortcuts::sync(prefix) {
        eprintln!("Warning: shortcut import failed: {error}");
    }
    Ok(status.code().unwrap_or(1))
}

fn notify(message: &str) {
    // Notifications are best effort; diagnostics remain in the log.
    if let Ok(mut child) = Command::new("notify-send")
        .args(["--app-name=Proton Run", "--", "Proton Run", message])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        let _ = child.wait();
    }
}

fn background(file: &Path, extra: &[OsString], prefix: &Path) -> Result<()> {
    backend()?;
    let logs = xdg("XDG_STATE_HOME", ".local/state")?.join("proton-run/logs");
    fs::create_dir_all(&logs)?;
    let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let path = logs.join(format!("{timestamp}-{}.log", std::process::id()));
    let mut log = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    writeln!(log, "Target: {file:?}")?;
    Command::new(env::current_exe()?)
        .arg("__worker")
        .arg(&path)
        .arg(prefix)
        .arg(file)
        .args(extra)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .process_group(0)
        .spawn()?;
    println!("Started in background. Log: {}", path.display());
    Ok(())
}

fn desktop_quote(path: &Path) -> Result<String> {
    let text = path
        .to_str()
        .ok_or("Desktop entry requires a UTF-8 binary path")?;
    if text.contains(['\n', '\r']) {
        return Err("Invalid desktop entry path".into());
    }
    // Exec quoting is parsed after desktop-entry string unescaping.
    let mut result = String::from("\"");
    for c in text.chars() {
        match c {
            '\\' => result.push_str("\\\\\\\\"),
            '"' | '`' | '$' => {
                result.push_str("\\\\");
                result.push(c);
            }
            '%' => result.push_str("%%"),
            _ => result.push(c),
        }
    }
    result.push('"');
    Ok(result)
}

/// Best-effort symlink so `proton-run` is reachable from ~/.local/bin.
fn link_on_path(bin: &Path) {
    let Some(user_bin) = home().ok().map(|home| home.join(".local/bin")) else {
        return;
    };
    if let Err(err) = fs::create_dir_all(&user_bin) {
        eprintln!("Warning: could not create {}: {err}", user_bin.display());
        return;
    }
    let link = user_bin.join("proton-run");
    let existing = fs::symlink_metadata(&link);
    let needs_create = match &existing {
        Ok(meta) if meta.file_type().is_symlink() => {
            if fs::read_link(&link).ok().as_deref() == Some(bin) {
                false
            } else {
                if let Err(err) = fs::remove_file(&link) {
                    eprintln!("Warning: could not replace {}: {err}", link.display());
                    return;
                }
                true
            }
        }
        Ok(_) => {
            eprintln!(
                "Warning: {} already exists and is not a symlink; leaving it alone.",
                link.display()
            );
            false
        }
        Err(_) => true,
    };
    if !needs_create {
        return;
    }
    match std::os::unix::fs::symlink(bin, &link) {
        Ok(()) => println!("On PATH: {}", link.display()),
        Err(err) => eprintln!("Warning: could not create {}: {err}", link.display()),
    }
}

fn install_desktop() -> Result<()> {
    let root = data_dir()?;
    let bin = root.join("bin/proton-run");
    let applications = xdg("XDG_DATA_HOME", ".local/share")?.join("applications");
    let quoted = desktop_quote(&bin)?;
    fs::create_dir_all(bin.parent().unwrap())?;
    fs::create_dir_all(&applications)?;
    let source = env::current_exe()?;
    if fs::canonicalize(&bin).ok().as_ref() != Some(&source) {
        let temporary = bin.with_extension(format!("new-{}", std::process::id()));
        fs::copy(&source, &temporary)?;
        fs::set_permissions(&temporary, fs::Permissions::from_mode(0o755))?;
        fs::rename(temporary, &bin)?;
    }
    link_on_path(&bin);
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=Proton Run\nComment=Run Windows applications without Steam\nExec={quoted} run %f\nTerminal=false\nNoDisplay=false\nStartupNotify=true\nIcon=application-x-executable\nMimeType={}\nCategories=Utility;\nKeywords=windows;exe;msi;proton;wine;\n",
        MIME_TYPES.join(";")
    );
    fs::write(applications.join("proton-run.desktop"), entry)?;
    for mime in MIME_TYPES {
        let status = Command::new("xdg-mime")
            .args(["default", "proton-run.desktop", mime])
            .status()?;
        if !status.success() {
            return Err(
                format!("xdg-mime failed for {mime}; desktop installation may be partial").into(),
            );
        }
    }
    match Command::new("update-desktop-database")
        .arg(&applications)
        .status()
    {
        Ok(status) if status.success() => {}
        _ => eprintln!(
            "Warning: desktop MIME cache was not refreshed; install desktop-file-utils if needed."
        ),
    }
    println!(
        "Installed: {}\nEXE/MSI associations registered for this user.",
        bin.display()
    );
    Ok(())
}

fn execute() -> Result<i32> {
    let mut args: Vec<OsString> = env::args_os().skip(1).collect();
    let Some(first) = args.first() else {
        println!("{HELP}");
        return Ok(0);
    };
    match first.to_str() {
        Some("--help" | "-h" | "help") => {
            println!("{HELP}");
            Ok(0)
        }
        Some("--version") => {
            println!("proton-run {}", env!("CARGO_PKG_VERSION"));
            Ok(0)
        }
        Some("doctor") => {
            println!("Prefix: {}", prefix()?.display());
            println!("Data: {}", data_dir()?.display());
            println!("Backend: {}", backend()?.display());
            println!(
                "Backend found. Proton/runtime and Windows app compatibility are not verified."
            );
            Ok(0)
        }
        Some("install-desktop") => {
            install_desktop()?;
            Ok(0)
        }
        Some("sync-shortcuts") => {
            let count = shortcuts::sync(&prefix()?)?;
            println!("Synced {count} Windows shortcuts.");
            Ok(0)
        }
        Some("shortcut") => {
            if args.len() != 3 {
                return Err("Usage: proton-run shortcut PREFIX FILE.lnk".into());
            }
            let prefix = fs::canonicalize(&args[1])?;
            if !prefix.is_dir() {
                return Err("Prefix must be a directory".into());
            }
            let file = target(&args[2])?;
            if kind(&file)? != Kind::Shortcut {
                return Err("Expected a .lnk shortcut".into());
            }
            background(&file, &[], &prefix)?;
            Ok(0)
        }
        Some("__worker") => {
            if args.len() < 4 {
                return Err("Invalid worker arguments".into());
            }
            let log = PathBuf::from(&args[1]);
            let prefix = PathBuf::from(&args[2]);
            let result = target(&args[3]).and_then(|file| run_wait(&file, &args[4..], &prefix));
            match result {
                Ok(0) => Ok(0),
                Ok(code) => {
                    eprintln!("Backend exited with code {code}");
                    notify(&format!(
                        "Application exited with code {code}. Log: {}",
                        log.display()
                    ));
                    Ok(code)
                }
                Err(error) => {
                    eprintln!("{error}");
                    notify(&format!("{error}\nLog: {}", log.display()));
                    Ok(1)
                }
            }
        }
        _ => {
            let wait = first == "wait";
            if wait || first == "run" {
                args.remove(0);
            }
            let file = target(args.first().ok_or("Missing .exe or .msi path")?)?;
            if wait {
                run_wait(&file, &args[1..], &prefix()?)
            } else {
                background(&file, &args[1..], &prefix()?)?;
                Ok(0)
            }
        }
    }
}

fn main() {
    let code = match execute() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("proton-run: {error}");
            // A desktop launch has no terminal in which to display errors.
            use io::IsTerminal;
            if !io::stderr().is_terminal() {
                notify(&error.to_string());
            }
            1
        }
    };
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_are_case_insensitive() {
        assert_eq!(kind(Path::new("setup.MSI")).unwrap(), Kind::Msi);
        assert_eq!(kind(Path::new("app.ExE")).unwrap(), Kind::Exe);
        assert!(kind(Path::new("file.exe.sh")).is_err());
        assert!(kind(Path::new("file")).is_err());
    }

    #[test]
    fn exe_arguments_are_not_shell_interpreted() {
        let command = launch_command(
            Path::new("/bin/umu-run"),
            Path::new("/tmp/a b.exe"),
            &["; touch nope".into()],
            Path::new("/tmp/prefix"),
            false,
        )
        .unwrap();
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            vec![OsStr::new("/tmp/a b.exe"), OsStr::new("; touch nope")]
        );
        assert_eq!(command.get_current_dir(), Some(Path::new("/tmp")));
    }

    #[test]
    fn msi_uses_windows_path_and_preserves_arguments() {
        let command = launch_command(
            Path::new("/bin/umu-run"),
            Path::new("/tmp/my setup.msi"),
            &["/passive".into()],
            Path::new("/tmp/prefix"),
            false,
        )
        .unwrap();
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            vec!["msiexec", "/i", "Z:\\tmp\\my setup.msi", "/passive"]
        );
    }

    #[test]
    fn desktop_exec_escaping() {
        assert_eq!(
            desktop_quote(Path::new("/tmp/a b%/run")).unwrap(),
            "\"/tmp/a b%%/run\""
        );
        assert_eq!(
            desktop_quote(Path::new("/tmp/$x")).unwrap(),
            "\"/tmp/\\\\$x\""
        );
        assert!(desktop_quote(Path::new("/tmp/a\nb")).is_err());
    }
}
