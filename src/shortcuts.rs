//! Export shortcut filenames, without interpreting their contents.
//! When the same shortcut name exists in a user's Start Menu and Desktop, the
//! Start Menu entry is kept to avoid duplicate menu items.
//! Traversal rejects symlinks at every component below the canonical prefix. As
//! with other std path-based filesystem operations, concurrent hostile renames
//! are not prevented; sync assumes the prefix is not being adversarially mutated.

use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

const MAX_DEPTH: usize = 32;
const COMMON: &str = "drive_c/ProgramData/Microsoft/Windows/Start Menu";
const MENU: &str = "AppData/Roaming/Microsoft/Windows/Start Menu";
static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Returns the number of current exported shortcuts, including unchanged ones.
/// Scan/render failures leave all existing entries untouched. Write failures may
/// leave some entries updated, but never trigger stale-entry deletion.
pub(crate) fn sync(prefix: &Path) -> crate::Result<usize> {
    let prefix = match fs::canonicalize(prefix) {
        Ok(path) => path,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            println!(
                "No Windows prefix at {} yet. Open an EXE/MSI first; there are no shortcuts to import.",
                prefix.display()
            );
            // Do not create an empty prefix or remove previously exported entries.
            return Ok(0);
        }
        Err(error) => {
            return Err(format!("Cannot open Windows prefix {}: {error}", prefix.display()).into());
        }
    };
    let installed = crate::data_dir()?.join("bin/proton-run");
    let binary = if crate::executable(&installed) {
        installed
    } else {
        std::env::current_exe()?
    };
    let applications = crate::xdg("XDG_DATA_HOME", ".local/share")?.join("applications");
    let icon_dir = crate::data_dir()?.join("icons");
    sync_into(&prefix, &binary, &applications, &icon_dir)
}

// Check all components, not merely the final Start Menu/Desktop directory.
fn directory(prefix: &Path, relative: &Path) -> io::Result<Option<PathBuf>> {
    let mut path = prefix.to_path_buf();
    for component in relative.components() {
        path.push(component);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_symlink() => return Ok(None),
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::NotADirectory,
                    path.display().to_string(),
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        }
    }
    Ok(Some(path))
}

fn walk(path: &Path, depth: usize, found: &mut Vec<PathBuf>) -> crate::Result<()> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            if depth == MAX_DEPTH {
                return Err(format!(
                    "Shortcut scan depth limit reached: {}",
                    entry.path().display()
                )
                .into());
            }
            walk(&entry.path(), depth + 1, found)?;
        } else if kind.is_file()
            && entry
                .path()
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("lnk"))
        {
            found.push(entry.path());
        }
    }
    Ok(())
}

fn discover(prefix: &Path) -> crate::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    if let Some(common) = directory(prefix, Path::new(COMMON))? {
        walk(&common, 0, &mut found)?;
    }
    if let Some(users) = directory(prefix, Path::new("drive_c/users"))? {
        for user in fs::read_dir(users)? {
            let user = user?;
            if !user.file_type()?.is_dir() {
                continue;
            }
            let mut menu_names = std::collections::BTreeSet::new();
            let relative = Path::new("drive_c/users").join(user.file_name()).join(MENU);
            if let Some(root) = directory(prefix, &relative)? {
                let mut menu = Vec::new();
                walk(&root, 0, &mut menu)?;
                for p in &menu {
                    if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                        menu_names.insert(stem.to_ascii_lowercase());
                    }
                }
                found.extend(menu);
            }
            let relative = Path::new("drive_c/users")
                .join(user.file_name())
                .join("Desktop");
            if let Some(root) = directory(prefix, &relative)? {
                let mut desktop = Vec::new();
                walk(&root, 0, &mut desktop)?;
                for p in desktop {
                    let dominated = p
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .is_some_and(|s| menu_names.contains(&s.to_ascii_lowercase()));
                    if !dominated {
                        found.push(p);
                    }
                }
            }
        }
    }
    found.sort();
    Ok(found)
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut result = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(result, "{byte:02x}").unwrap();
    }
    result
}

fn identity(prefix: &Path, relative: &Path) -> String {
    // FNV-1a, with a NUL separator (not valid in either filesystem path).
    let mut hash = 0xcbf29ce484222325u64;
    for byte in prefix
        .as_os_str()
        .as_bytes()
        .iter()
        .copied()
        .chain(std::iter::once(0))
        .chain(relative.as_os_str().as_bytes().iter().copied())
    {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
    }
    format!("proton-run-app-{hash:016x}.desktop")
}

fn owner(prefix: &Path) -> String {
    format!(
        "# proton-run-shortcuts-v1 prefix={}\n",
        hex(prefix.as_os_str().as_bytes())
    )
}

fn marker(prefix: &Path, relative: &Path) -> String {
    format!(
        "{}# relative={}\n",
        owner(prefix),
        hex(relative.as_os_str().as_bytes())
    )
}

fn name_escape(name: &str) -> crate::Result<String> {
    let mut result = String::new();
    for c in name.chars() {
        match c {
            '\\' => result.push_str("\\\\"),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            ' ' => result.push_str("\\s"),
            c if c.is_control() => {
                return Err("Unsupported control character in shortcut name".into());
            }
            c => result.push(c),
        }
    }
    Ok(result)
}

fn windows_to_unix(prefix: &Path, win: &str) -> Option<PathBuf> {
    let rest = win
        .strip_prefix("C:\\")
        .or_else(|| win.strip_prefix("c:\\"))
        .or_else(|| win.strip_prefix("C:/"))
        .or_else(|| win.strip_prefix("c:/"))?;
    let mut path = prefix.join("drive_c");
    for part in rest.split(['\\', '/']) {
        if part.is_empty() || part == "." || part == ".." {
            continue;
        }
        path.push(part);
    }
    Some(path)
}

fn lnk_strings(bytes: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 8 <= bytes.len() {
        let mut s = String::new();
        let mut j = i;
        while j + 1 < bytes.len() {
            let c = u16::from_le_bytes([bytes[j], bytes[j + 1]]);
            if c == 0 {
                break;
            }
            if ((0x20..=0x7e).contains(&c) || c >= 0x80)
                && let Some(ch) = char::from_u32(c as u32)
            {
                s.push(ch);
                j += 2;
                continue;
            }
            break;
        }
        if s.chars().count() >= 4 && j + 1 < bytes.len() && bytes[j] == 0 && bytes[j + 1] == 0 {
            out.push(s);
            i = j + 2;
        } else {
            i += 1;
        }
    }
    // also ASCII
    let mut cur = String::new();
    for &b in bytes {
        if (0x20..=0x7e).contains(&b) {
            cur.push(b as char);
        } else {
            if cur.len() >= 4 {
                out.push(cur.clone());
            }
            cur.clear();
        }
    }
    if cur.len() >= 4 {
        out.push(cur);
    }
    out
}

fn lnk_target(prefix: &Path, lnk: &Path) -> Option<PathBuf> {
    let bytes = fs::read(lnk).ok()?;
    let strings = lnk_strings(&bytes);
    // Prefer explicit exe path
    for s in &strings {
        let lower = s.to_ascii_lowercase();
        if lower.ends_with(".exe")
            && (s.starts_with("C:\\") || s.starts_with("c:\\"))
            && let Some(p) = windows_to_unix(prefix, s)
            && p.is_file()
        {
            return Some(p);
        }
    }
    for s in &strings {
        if (s.starts_with("C:\\") || s.starts_with("c:\\"))
            && let Some(p) = windows_to_unix(prefix, s)
            && p.is_file()
        {
            return Some(p);
        }
    }
    None
}

fn command_exists(name: &str) -> bool {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|dir| crate::executable(&dir.join(name))))
        .unwrap_or(false)
}

fn extract_icon(prefix: &Path, lnk: &Path, icon_dir: &Path) -> Option<PathBuf> {
    let exe = lnk_target(prefix, lnk)?;
    let key = super_hash(prefix, &exe);
    let out = icon_dir.join(format!("{key}.png"));
    if out.is_file() {
        return Some(out);
    }
    fs::create_dir_all(icon_dir).ok()?;

    if command_exists("wrestool") && command_exists("icotool") {
        let tmp = icon_dir.join(format!("{key}.tmp.ico"));
        let status = std::process::Command::new("wrestool")
            .args(["-x", "-t", "14"])
            .arg(&exe)
            .output()
            .ok()?;
        if !status.status.success() || status.stdout.is_empty() {
            return None;
        }
        fs::write(&tmp, &status.stdout).ok()?;
        // pick largest icon by trying to extract all and taking biggest png
        let tmp_png = icon_dir.join(format!("{key}.tmp.png"));
        let ok = std::process::Command::new("icotool")
            .args(["-x", "-o"])
            .arg(&tmp_png)
            .arg(&tmp)
            .status()
            .ok()?
            .success();
        let _ = fs::remove_file(&tmp);
        // icotool may produce multiple files with _WxH_ naming; find best
        let mut best: Option<(u64, PathBuf)> = None;
        if let Ok(entries) = fs::read_dir(icon_dir) {
            for e in entries.flatten() {
                let name = e.file_name();
                let name = name.to_string_lossy();
                if name.starts_with(&format!("{key}.tmp")) && name.ends_with(".png") {
                    let size = e.metadata().ok().map(|m| m.len()).unwrap_or(0);
                    if best.as_ref().map(|(s, _)| size > *s).unwrap_or(true) {
                        best = Some((size, e.path()));
                    }
                }
            }
        }
        if let Some((_, p)) = best {
            let _ = fs::rename(&p, &out);
            // cleanup leftovers
            if let Ok(entries) = fs::read_dir(icon_dir) {
                for e in entries.flatten() {
                    let name = e.file_name();
                    let name = name.to_string_lossy();
                    if name.starts_with(&format!("{key}.tmp")) {
                        let _ = fs::remove_file(e.path());
                    }
                }
            }
            if out.is_file() {
                return Some(out);
            }
        }
        let _ = fs::remove_file(&tmp_png);
        if ok && out.is_file() {
            return Some(out);
        }
    }
    None
}

fn super_hash(prefix: &Path, path: &Path) -> String {
    // reuse same FNV-1a idea
    let mut hash = 0xcbf29ce484222325u64;
    for byte in prefix
        .as_os_str()
        .as_bytes()
        .iter()
        .copied()
        .chain(std::iter::once(0))
        .chain(path.as_os_str().as_bytes().iter().copied())
    {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

fn render(
    prefix: &Path,
    relative: &Path,
    link: &Path,
    binary: &Path,
    icon: Option<&Path>,
) -> crate::Result<String> {
    let name = relative
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("Shortcut name must be UTF-8")?;
    let icon = icon
        .and_then(|p| p.to_str())
        .unwrap_or("application-x-executable");
    Ok(format!(
        "{}[Desktop Entry]\nType=Application\nName={}\nIcon={}\nTerminal=false\nExec={} shortcut {} {}\n",
        marker(prefix, relative),
        name_escape(name)?,
        icon,
        crate::desktop_quote(binary)?,
        crate::desktop_quote(prefix)?,
        crate::desktop_quote(link)?
    ))
}

fn atomic_write(path: &Path, contents: &str) -> io::Result<()> {
    let (temporary, mut file) = loop {
        let temporary = path.with_extension(format!(
            "tmp-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Ok(file) => break (temporary, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let result = (|| {
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

// Only our exact two-line ownership header is inspected, never desktop commands.
fn owned_relative(contents: &str, prefix: &Path) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    let rest = contents.strip_prefix(&owner(prefix))?;
    let encoded = rest.lines().next()?.strip_prefix("# relative=")?;
    if encoded.len() % 2 != 0
        || !encoded
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    let bytes = (0..encoded.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&encoded[i..i + 2], 16).ok())
        .collect::<Option<Vec<_>>>()?;
    let relative = PathBuf::from(OsString::from_vec(bytes));
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return None;
    }
    contents
        .starts_with(&marker(prefix, &relative))
        .then_some(relative)
}

fn sync_into(
    prefix: &Path,
    binary: &Path,
    applications: &Path,
    icon_dir: &Path,
) -> crate::Result<usize> {
    let mut desired = BTreeMap::new();
    for link in discover(prefix)? {
        let relative = link.strip_prefix(prefix)?;
        let canonical = fs::canonicalize(&link)?;
        if canonical != link {
            return Err("Shortcut changed during scan".into());
        }
        let icon = extract_icon(prefix, &canonical, icon_dir);
        let contents = render(prefix, relative, &canonical, binary, icon.as_deref())?;
        if desired
            .insert(identity(prefix, relative), contents)
            .is_some()
        {
            return Err("Shortcut identity collision".into());
        }
    }
    fs::create_dir_all(applications)?;
    let mut existing = BTreeMap::new();
    let mut stale = Vec::new();
    for entry in fs::read_dir(applications)? {
        let entry = entry?;
        let filename = entry.file_name();
        let Some(name) = filename.to_str() else {
            continue;
        };
        if !name.starts_with("proton-run-app-") || !name.ends_with(".desktop") {
            continue;
        }
        if !entry.file_type()?.is_file() {
            if desired.contains_key(name) {
                return Err("Shortcut destination is not a regular file".into());
            }
            continue;
        }
        let bytes = fs::read(entry.path())?;
        let text = std::str::from_utf8(&bytes).ok();
        let relative = text.and_then(|s| owned_relative(s, prefix));
        let owned = relative.is_some_and(|r| identity(prefix, &r) == name);
        if let Some(wanted) = desired.get(name) {
            if !owned || text.and_then(|s| s.lines().nth(1)) != wanted.lines().nth(1) {
                return Err(format!("Refusing to replace unowned shortcut: {name}").into());
            }
            existing.insert(name.to_owned(), bytes);
        } else if owned {
            stale.push(entry.path());
        }
    }
    for (name, contents) in &desired {
        if existing.get(name).map(Vec::as_slice) != Some(contents.as_bytes()) {
            atomic_write(&applications.join(name), contents)?;
        }
    }
    for path in stale {
        fs::remove_file(path)?;
    }
    Ok(desired.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            loop {
                let path = std::env::temp_dir().join(format!(
                    "proton-shortcuts-test-{}-{}",
                    std::process::id(),
                    SEQUENCE.fetch_add(1, Ordering::Relaxed)
                ));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(fs::canonicalize(path).unwrap()),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(e) => panic!("{e}"),
                }
            }
        }
        fn file(&self, relative: &str) -> PathBuf {
            let path = self.0.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, b"not parsed").unwrap();
            path
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn discovery_skips_symlinks_and_dedupes_desktop_vs_menu() {
        let temp = Temp::new();
        temp.file(&format!("{COMMON}/Tools/日本語.LNK"));
        temp.file(&format!("drive_c/users/alice/{MENU}/Tools/日本語.lnk"));
        temp.file("drive_c/users/alice/Desktop/日本語.lnk");
        temp.file("drive_c/users/alice/Desktop/OnlyDesktop.lnk");
        temp.file("drive_c/users/alice/Desktop/ignored.txt");
        symlink(
            temp.0.join(COMMON),
            temp.0.join("drive_c/users/alice/Desktop/loop"),
        )
        .unwrap();
        symlink(
            temp.0.join(COMMON),
            temp.0.join("drive_c/users/alice/Desktop/link.lnk"),
        )
        .unwrap();
        symlink(
            temp.0.join("drive_c/users/alice"),
            temp.0.join("drive_c/users/bob"),
        )
        .unwrap();
        // Common + user Start Menu + Desktop-only entry; Desktop duplicate of menu is skipped.
        assert_eq!(discover(&temp.0).unwrap().len(), 3);
        let other = Temp::new();
        fs::create_dir(other.0.join("drive_c")).unwrap();
        symlink(
            temp.0.join("drive_c/ProgramData"),
            other.0.join("drive_c/ProgramData"),
        )
        .unwrap();
        assert!(discover(&other.0).unwrap().is_empty());
    }

    #[test]
    fn rendering_and_identity() {
        let prefix = Path::new("/prefix with %");
        let relative = Path::new("Desktop/ 日本語\\name.lnk");
        let text = render(
            prefix,
            relative,
            &prefix.join(relative),
            Path::new("/bin/proton run"),
            None,
        )
        .unwrap();
        assert!(text.contains("Name=\\s日本語\\\\name\n"));
        assert!(text.contains("Exec=\"/bin/proton run\" shortcut \"/prefix with %%\""));
        assert!(text.contains("Icon=application-x-executable\nTerminal=false\n"));
        assert_eq!(
            name_escape("a\nExec=bad\r\t").unwrap(),
            "a\\nExec=bad\\r\\t"
        );
        assert_eq!(owned_relative(&text, prefix).unwrap(), relative);
        assert!(owned_relative(&text, Path::new("/other")).is_none());
        assert_ne!(
            identity(prefix, relative),
            identity(Path::new("/other"), relative)
        );
        assert_eq!(identity(prefix, relative), identity(prefix, relative));
        assert!(
            render(
                prefix,
                Path::new("a\nb.lnk"),
                Path::new("/a\nb.lnk"),
                Path::new("/bin/run"),
                None,
            )
            .is_err()
        );
    }

    #[test]
    fn sync_is_idempotent_and_cleanup_is_scoped() {
        let temp = Temp::new();
        let apps = temp.0.join("applications");
        let link = temp.file(&format!("{COMMON}/App.lnk"));
        let bin = Path::new("/bin/proton-run");
        assert_eq!(
            sync_into(&temp.0, bin, &apps, &apps.join("icons")).unwrap(),
            1
        );
        let dest = apps.join(identity(&temp.0, link.strip_prefix(&temp.0).unwrap()));
        let modified = fs::metadata(&dest).unwrap().modified().unwrap();
        assert_eq!(
            sync_into(&temp.0, bin, &apps, &apps.join("icons")).unwrap(),
            1
        );
        assert_eq!(fs::metadata(&dest).unwrap().modified().unwrap(), modified);
        let other = Path::new("/other-prefix");
        let relative = Path::new("Desktop/Other.lnk");
        let unrelated = apps.join(identity(other, relative));
        fs::write(
            &unrelated,
            render(other, relative, &other.join(relative), bin, None).unwrap(),
        )
        .unwrap();
        fs::remove_file(&link).unwrap();
        assert_eq!(
            sync_into(&temp.0, bin, &apps, &apps.join("icons")).unwrap(),
            0
        );
        assert!(!dest.exists());
        assert!(unrelated.exists());
    }

    #[test]
    fn incomplete_scan_never_removes_stale_entries() {
        let temp = Temp::new();
        let apps = temp.0.join("applications");
        let link = temp.file(&format!("{COMMON}/App.lnk"));
        let bin = Path::new("/bin/run");
        sync_into(&temp.0, bin, &apps, &apps.join("icons")).unwrap();
        fs::remove_file(link).unwrap();
        let mut deep = temp.0.join(COMMON);
        for _ in 0..=MAX_DEPTH {
            deep.push("nested");
        }
        fs::create_dir_all(deep).unwrap();
        assert!(sync_into(&temp.0, bin, &apps, &apps.join("icons")).is_err());
        assert_eq!(fs::read_dir(&apps).unwrap().count(), 1);
    }

    #[test]
    fn refuses_unowned_destination() {
        let temp = Temp::new();
        let relative = format!("{COMMON}/App.lnk");
        temp.file(&relative);
        let apps = temp.0.join("applications");
        fs::create_dir(&apps).unwrap();
        let dest = apps.join(identity(&temp.0, Path::new(&relative)));
        fs::write(&dest, "[Desktop Entry]\nExec=never execute this\n").unwrap();
        assert!(sync_into(&temp.0, Path::new("/bin/run"), &apps, &apps.join("icons")).is_err());
        assert_eq!(
            fs::read_to_string(dest).unwrap(),
            "[Desktop Entry]\nExec=never execute this\n"
        );
    }
}
