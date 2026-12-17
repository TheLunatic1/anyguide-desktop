//! Files and folders. Every path is first resolved to where it really leads,
//! so that no spelling of a protected place gets through.

use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf, Prefix};

use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    GetFileInformationByHandle, GetVolumeNameForVolumeMountPointW,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW,
};
use windows::Win32::UI::Shell::{
    FOF_NO_UI, FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FileOperation, IFileOperation, IShellItem,
    SHCreateItemFromParsingName, SHQUERYRBINFO, SHQueryRecycleBinW,
};
use windows::core::HSTRING;

/// In bytes. More than a model can take in anyway.
const MAX_READ: u64 = 100_000;
pub const MAX_WRITE: usize = 1_000_000;
const MAX_LISTED: usize = 200;
const MAX_FOUND: usize = 100;
/// How many files and folders one search may look at.
const MAX_VISITED: usize = 50_000;

/// What identifies a file on this PC, however its path is spelled.
type Id = (u32, u64);

/// The places these tools must never read or change: AnyGuide's own settings,
/// maps and program, and where Windows keeps saved passwords. Otherwise an AI
/// could change its own rules or read keys.
pub struct Guard {
    roots: Vec<PathBuf>,
    /// The roots and what is in them, to catch links that lead there.
    ids: Vec<Id>,
}

impl Guard {
    pub fn new() -> Self {
        let folder = |variable: &str, rest: &str| {
            let base = std::env::var_os(variable)?;
            Some(PathBuf::from(base).join(rest))
        };
        let roots = [
            folder("LOCALAPPDATA", "AnyGuide"),
            folder("LOCALAPPDATA", r"Microsoft\Credentials"),
            folder("LOCALAPPDATA", r"Microsoft\Vault"),
            folder("APPDATA", r"Microsoft\Credentials"),
            folder("APPDATA", r"Microsoft\Protect"),
            folder("APPDATA", r"Microsoft\Vault"),
            std::env::current_exe().ok(),
        ];
        Self::of(roots.into_iter().flatten())
    }

    pub fn of(roots: impl IntoIterator<Item = PathBuf>) -> Self {
        let roots: Vec<PathBuf> = roots.into_iter().map(|r| real(&r).unwrap_or(r)).collect();
        let mut ids = Vec::new();
        for root in &roots {
            collect_ids(root, 3, &mut ids);
        }
        Self { roots, ids }
    }

    /// Turns what an AI wrote into the real path, or refuses.
    pub fn resolve(&self, text: &str) -> Result<PathBuf> {
        let path = real(&spelled_plainly(text)?)?;
        if self.is_inside(&path) {
            bail!(
                "AnyGuide does not touch \"{}\": it holds its own settings or saved passwords",
                path.display()
            );
        }
        Ok(path)
    }

    /// The same for something that is moved, copied or deleted with all that
    /// is in it, so it must not contain a protected place either.
    pub fn resolve_whole(&self, text: &str) -> Result<PathBuf> {
        let path = self.resolve(text)?;
        if self.contains_protected(&path) {
            bail!(
                "\"{}\" contains AnyGuide's own files or saved passwords, so it stays as it is",
                path.display()
            );
        }
        Ok(path)
    }

    /// Whether a text, such as a command, spells out a protected place.
    pub fn is_named_in(&self, text: &str) -> bool {
        let text = text.to_lowercase().replace('/', "\\");
        let named = |root: &PathBuf| text.contains(&root.to_string_lossy().to_lowercase());
        self.roots.iter().any(named)
    }

    fn is_inside(&self, path: &Path) -> bool {
        path.ancestors().any(|part| self.is(part))
    }

    /// Whether this very file or folder is protected, by name or because it
    /// is the same one under another name: a hard link, or a path through
    /// another name for the same disk.
    fn is(&self, path: &Path) -> bool {
        let known = |id| self.ids.contains(&id);
        self.roots.iter().any(|root| starts_with(path, root))
            || (path.exists() && id(path).is_none_or(known))
    }

    fn contains_protected(&self, path: &Path) -> bool {
        let Some(own) = id(path) else {
            return !path.exists() && self.roots.iter().any(|root| starts_with(root, path));
        };
        let holds = |root: &PathBuf| {
            starts_with(root, path) || root.ancestors().any(|a| id(a) == Some(own))
        };
        self.roots.iter().any(holds)
    }
}

/// Refuses spellings that Windows reads differently from how they look.
fn spelled_plainly(text: &str) -> Result<PathBuf> {
    super::check_plain(text)?;
    let path = PathBuf::from(text.trim().replace('/', "\\"));
    let whole = path.display();
    for part in path.components() {
        match part {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(_) | Prefix::UNC(..) => {}
                _ => bail!("\"{whole}\" is not an ordinary path; write it like C:\\folder\\file"),
            },
            Component::Normal(name) => {
                let name = name.to_string_lossy();
                // Windows drops these at the end of a name, and a colon starts
                // a hidden second part of a file.
                let odd = name.ends_with(['.', ' '])
                    || name.contains([':', '*', '?', '"', '<', '>', '|'])
                    || is_device(&name);
                if odd {
                    bail!("\"{whole}\" has a name that Windows does not allow");
                }
            }
            Component::ParentDir | Component::CurDir => {
                bail!("\"{whole}\" must be a full path without \"..\"")
            }
            Component::RootDir => {}
        }
    }
    if !path.is_absolute() {
        bail!("\"{whole}\" must be a full path, starting with the drive, like C:\\folder\\file");
    }
    Ok(path)
}

/// Names such as NUL and COM1 are not files but devices, in any folder and
/// with any ending. Reading one can wait for ever.
fn is_device(name: &str) -> bool {
    let name = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim()
        .to_uppercase();
    let numbered = |kind: &str| {
        let number = name.strip_prefix(kind);
        number.is_some_and(|n| n.len() == 1 && n != "0" && n.chars().all(|c| c.is_ascii_digit()))
    };
    ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&name.as_str())
        || numbered("COM")
        || numbered("LPT")
}

/// Where a path really leads: links, junctions and short names are followed
/// as far as the path exists, and the rest is added unchanged.
fn real(path: &Path) -> Result<PathBuf> {
    let mut rest = Vec::new();
    let mut existing = path;
    let resolved = loop {
        match fs::canonicalize(existing) {
            Ok(resolved) => break resolved,
            Err(e) => {
                let parent = existing.parent().zip(existing.file_name());
                let Some((parent, name)) = parent else {
                    bail!("\"{}\" cannot be reached: {e}", path.display());
                };
                rest.push(name);
                existing = parent;
            }
        }
    };
    let mut full = readable(&resolved);
    full.extend(rest.into_iter().rev());
    Ok(full)
}

/// Without the prefix Windows adds to resolved paths, which few programs and
/// no person expects.
fn readable(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\UNC\") {
        Some(share) => PathBuf::from(format!(r"\\{share}")),
        None => PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text)),
    }
}

/// Whether `path` is `root` or inside it. Windows ignores case.
fn starts_with(path: &Path, root: &Path) -> bool {
    let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    lower(path).starts_with(lower(root))
}

fn id(path: &Path) -> Option<Id> {
    // Asking for no access at all works even where reading is not allowed.
    let file = OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(path)
        .ok()?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }.ok()?;
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    Some((info.dwVolumeSerialNumber, index))
}

fn collect_ids(path: &Path, depth: u32, ids: &mut Vec<Id>) {
    ids.extend(id(path));
    if depth == 0 || ids.len() > 2000 || is_link(path) {
        return;
    }
    for entry in fs::read_dir(path).into_iter().flatten().flatten() {
        collect_ids(&entry.path(), depth - 1, ids);
    }
}

fn is_link(path: &Path) -> bool {
    let attributes = fs::symlink_metadata(path).map(|m| m.file_attributes());
    attributes.is_ok_and(|a| a & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0)
}

pub fn list_folder(guard: &Guard, folder: &str) -> Result<String> {
    let folder = guard.resolve(folder)?;
    let entries = fs::read_dir(&folder).with_context(|| cannot("list", &folder))?;
    let mut lines: Vec<String> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        lines.push(match entry.metadata() {
            Ok(m) if m.is_dir() => format!("{name}\\"),
            Ok(m) => format!("{name}  ({})", size(m.len())),
            Err(_) => name,
        });
    }
    lines.sort_by_key(|line| (!line.ends_with('\\'), line.to_lowercase()));
    let total = lines.len();
    lines.truncate(MAX_LISTED);
    let mut text = format!(
        "{} holds {total} things:\n{}",
        folder.display(),
        lines.join("\n")
    );
    if total > MAX_LISTED {
        write!(
            text,
            "\n[Only the first {MAX_LISTED} are shown. Use find_files.]"
        )?;
    }
    Ok(text)
}

/// Finds files and folders whose name matches, where * stands for anything.
pub fn find_files(guard: &Guard, folder: &str, pattern: &str) -> Result<String> {
    let folder = guard.resolve(folder)?;
    if !folder.is_dir() {
        bail!("\"{}\" is not a folder", folder.display());
    }
    let pattern = pattern.trim().to_lowercase();
    let (mut found, mut visited) = (Vec::new(), 0);
    let mut waiting = vec![folder.clone()];
    while let Some(next) = waiting.pop() {
        for entry in fs::read_dir(&next).into_iter().flatten().flatten() {
            visited += 1;
            let path = entry.path();
            if matches(
                &pattern,
                &entry.file_name().to_string_lossy().to_lowercase(),
            ) {
                found.push(path.display().to_string());
            }
            // Links are not followed: they can lead anywhere, or in circles.
            if path.is_dir() && !is_link(&path) && !guard.is(&path) {
                waiting.push(path);
            }
        }
        if found.len() >= MAX_FOUND || visited >= MAX_VISITED {
            break;
        }
    }
    let complete = waiting.is_empty() && found.len() <= MAX_FOUND;
    found.truncate(MAX_FOUND);
    let mut text = match found.is_empty() {
        true => format!("Nothing in {} matches \"{pattern}\".", folder.display()),
        false => found.join("\n"),
    };
    if !complete {
        text += "\n[The search stopped early, so there may be more. Search a smaller folder.]";
    }
    Ok(text)
}

/// Whether a name fits a pattern with * and ?. Without either, the pattern
/// only has to be part of the name.
fn matches(pattern: &str, name: &str) -> bool {
    if !pattern.contains(['*', '?']) {
        return name.contains(pattern);
    }
    let (pattern, name): (Vec<char>, Vec<char>) =
        (pattern.chars().collect(), name.chars().collect());
    // Whether the pattern up to p can stand for the name up to n.
    let mut fits = vec![vec![false; name.len() + 1]; pattern.len() + 1];
    fits[0][0] = true;
    for p in 1..=pattern.len() {
        let star = pattern[p - 1] == '*';
        fits[p][0] = star && fits[p - 1][0];
        for n in 1..=name.len() {
            fits[p][n] = match pattern[p - 1] {
                '*' => fits[p - 1][n] || fits[p][n - 1],
                '?' => fits[p - 1][n - 1],
                c => c == name[n - 1] && fits[p - 1][n - 1],
            };
        }
    }
    fits[pattern.len()][name.len()]
}

/// Keys and passwords that programs keep in plain files. Reading one is
/// asked about in every mode, like the clipboard.
pub fn looks_secret(path: &Path) -> bool {
    const FOLDERS: &[&str] = &[".ssh", ".aws", ".azure", ".gnupg", ".kube", ".docker"];
    const NAMES: &[&str] = &[
        ".env",
        ".netrc",
        "_netrc",
        ".npmrc",
        ".pypirc",
        ".git-credentials",
    ];
    const KINDS: &[&str] = &["pem", "key", "pfx", "p12", "ppk", "kdbx", "ovpn"];
    let lower = |part: &std::ffi::OsStr| part.to_string_lossy().to_lowercase();
    let name = path.file_name().map(lower).unwrap_or_default();
    path.components()
        .any(|part| FOLDERS.contains(&lower(part.as_os_str()).as_str()))
        || NAMES.iter().any(|secret| name.starts_with(secret))
        || path
            .extension()
            .is_some_and(|kind| KINDS.contains(&lower(kind).as_str()))
}

pub fn read_file(path: &Path) -> Result<String> {
    use std::io::Read;
    let file = File::open(path).with_context(|| cannot("read", path))?;
    let total = file.metadata()?.len();
    let mut bytes = Vec::new();
    file.take(MAX_READ).read_to_end(&mut bytes)?;
    let mut text = decode(&bytes).with_context(|| {
        format!(
            "\"{}\" is not a text file, so it cannot be shown",
            path.display()
        )
    })?;
    if total > MAX_READ {
        write!(
            text,
            "\n[Cut off: this is the first {} of {}.]",
            size(MAX_READ),
            size(total)
        )?;
    }
    Ok(text)
}

/// Text in UTF-8, or in UTF-16 as older Windows programs save it.
fn decode(bytes: &[u8]) -> Option<String> {
    if let Some(wide) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let units = wide
            .as_chunks()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair));
        return String::from_utf16(&units.collect::<Vec<_>>()).ok();
    }
    if bytes.contains(&0) {
        return None;
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text.into()),
        // The cut may have gone through the middle of a character.
        Err(e) if bytes.len() - e.valid_up_to() < 4 && e.error_len().is_none() => {
            Some(String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into_owned())
        }
        Err(_) => None,
    }
}

pub fn write_file(path: &Path, content: &str) -> Result<String> {
    if path.is_dir() {
        bail!("\"{}\" is a folder", path.display());
    }
    fs::write(path, content).with_context(|| cannot("write", path))?;
    Ok(format!(
        "Wrote {} to {}",
        size(content.len() as u64),
        path.display()
    ))
}

/// Nothing is ever overwritten by moving or copying.
fn check_free(to: &Path) -> Result<()> {
    if to.exists() {
        bail!("\"{}\" already exists; choose another name", to.display());
    }
    Ok(())
}

pub fn move_path(from: &Path, to: &Path) -> Result<String> {
    check_free(to)?;
    fs::rename(from, to).with_context(|| {
        let (from, to) = (from.display(), to.display());
        format!("\"{from}\" could not be moved to \"{to}\"; to another drive, copy it instead")
    })?;
    Ok(format!("Moved {} to {}", from.display(), to.display()))
}

pub fn copy_path(from: &Path, to: &Path) -> Result<String> {
    check_free(to)?;
    if starts_with(to, from) {
        bail!("a folder cannot be copied into itself");
    }
    let mut copied = 0;
    copy_all(from, to, &mut copied).with_context(|| cannot("copy", from))?;
    Ok(format!(
        "Copied {copied} files from {} to {}",
        from.display(),
        to.display()
    ))
}

fn copy_all(from: &Path, to: &Path, copied: &mut u32) -> std::io::Result<()> {
    if is_link(from) {
        // Copying what a link leads to could pull in anything.
        return Ok(());
    }
    if !from.is_dir() {
        *copied += 1;
        return fs::copy(from, to).map(|_| ());
    }
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        copy_all(&entry.path(), &to.join(entry.file_name()), copied)?;
    }
    Ok(())
}

/// Moves a file or folder to the Recycle Bin, where the person can get it
/// back. If Windows cannot do that, nothing is deleted.
pub fn recycle(path: &Path) -> Result<String> {
    if !path.exists() {
        bail!("\"{}\" does not exist", path.display());
    }
    check_bin(path)?;
    let name = HSTRING::from(path.as_os_str());
    // The file operations of Windows insist on a thread of their own kind.
    let done = std::thread::spawn(move || -> windows::core::Result<bool> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let result = (|| {
                let operation: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
                // Without the second flag, Windows deletes for good whatever
                // does not fit in the bin.
                operation
                    .SetOperationFlags(FOF_NO_UI | FOFX_RECYCLEONDELETE | FOFX_EARLYFAILURE)?;
                let item: IShellItem = SHCreateItemFromParsingName(&name, None)?;
                operation.DeleteItem(&item, None)?;
                operation.PerformOperations()?;
                Ok(!operation.GetAnyOperationsAborted()?.as_bool())
            })();
            CoUninitialize();
            result
        }
    });
    let done = done.join().ok().context("Windows did not answer")?;
    if !done.with_context(|| cannot("move to the Recycle Bin", path))? || path.exists() {
        bail!(
            "\"{}\" could not be moved to the Recycle Bin, so it was not deleted",
            path.display()
        );
    }
    Ok(format!("Moved {} to the Recycle Bin", path.display()))
}

/// Windows deletes for good, without a word, what the Recycle Bin cannot
/// take. So this makes sure beforehand that the bin will take it.
fn check_bin(path: &Path) -> Result<()> {
    let whole = path.display();
    let text = path.to_string_lossy();
    let drive = text.get(..3).filter(|d| d.ends_with(":\\"));
    let drive = drive.with_context(|| {
        format!("\"{whole}\" is on a network, where there is no Recycle Bin, so it was not deleted")
    })?;
    let drive = HSTRING::from(drive);
    let mut bin = SHQUERYRBINFO {
        cbSize: size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    let mut volume = [0u16; 64];
    let known = unsafe {
        SHQueryRecycleBinW(&drive, &mut bin).is_ok()
            && GetVolumeNameForVolumeMountPointW(&drive, &mut volume).is_ok()
    };
    if !known {
        bail!("the drive of \"{whole}\" has no Recycle Bin, so it was not deleted");
    }
    // The name looks like \\?\Volume{...}\ and the settings use the last part.
    let volume = String::from_utf16_lossy(&volume);
    let volume = volume.trim_end_matches(['\0', '\\']);
    let volume = volume.rsplit_once('{').map_or("", |(_, id)| id);
    let bins = r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket";
    let this_bin = format!(r"{bins}\Volume\{{{volume}");
    let policy = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer";
    let skipped = setting(HKEY_CURRENT_USER, &this_bin, "NukeOnDelete") == Some(1)
        || [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
            .iter()
            .any(|root| setting(*root, policy, "NoRecycleFiles") == Some(1));
    if skipped {
        bail!(
            "this PC is set to delete files for good instead of using the Recycle Bin, so \
             \"{whole}\" was not deleted"
        );
    }
    // In megabytes. Unknown until the bin of that drive was first used.
    let room = setting(HKEY_CURRENT_USER, &this_bin, "MaxCapacity");
    let room = room.map_or(1 << 30, |megabytes| u64::from(megabytes) << 20);
    if !fits(path, room) {
        bail!("\"{whole}\" is too big for the Recycle Bin, so it was not deleted");
    }
    Ok(())
}

fn setting(root: HKEY, key: &str, name: &str) -> Option<u32> {
    let (mut value, mut size) = (0u32, size_of::<u32>() as u32);
    let read = unsafe {
        RegGetValueW(
            root,
            &HSTRING::from(key),
            &HSTRING::from(name),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    read.is_ok().then_some(value)
}

/// Whether a file, or a folder with all that is in it, is at most this big.
fn fits(path: &Path, room: u64) -> bool {
    let (mut total, mut seen) = (0u64, 0u32);
    let mut waiting = vec![path.to_path_buf()];
    while let Some(next) = waiting.pop() {
        let Ok(about) = fs::symlink_metadata(&next) else {
            return false;
        };
        total += about.len();
        seen += 1;
        // Too much to count is also too much to keep.
        if total > room || seen > 200_000 {
            return false;
        }
        if about.is_dir() && !is_link(&next) {
            let Ok(entries) = fs::read_dir(&next) else {
                return false;
            };
            waiting.extend(entries.flatten().map(|e| e.path()));
        }
    }
    true
}

fn cannot(what: &str, path: &Path) -> String {
    format!("could not {what} \"{}\"", path.display())
}

pub fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} bytes"),
        1024..1_048_576 => format!("{} KB", bytes / 1024),
        1_048_576..1_073_741_824 => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
        _ => format!("{:.1} GB", bytes as f64 / 1_073_741_824.0),
    }
}

#[cfg(test)]
pub mod tests {
    use std::process::Command;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    /// A folder for one test, removed afterwards.
    pub struct Temp(pub PathBuf);

    impl Temp {
        pub fn new() -> Self {
            static COUNT: AtomicU32 = AtomicU32::new(0);
            let name = format!(
                "ag-test-{}-{}",
                std::process::id(),
                COUNT.fetch_add(1, Ordering::SeqCst)
            );
            let path = std::env::temp_dir().join(name);
            fs::create_dir_all(&path).unwrap();
            Self(real(&path).unwrap())
        }

        pub fn path(&self, name: &str) -> String {
            self.0.join(name).display().to_string()
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A folder with a protected folder "Own" that holds "rules.json".
    fn guarded() -> (Temp, Guard) {
        let temp = Temp::new();
        fs::create_dir(temp.0.join("Own")).unwrap();
        fs::write(temp.0.join("Own").join("rules.json"), "{}").unwrap();
        fs::write(temp.0.join("notes.txt"), "hello").unwrap();
        let guard = Guard::of([temp.0.join("Own")]);
        (temp, guard)
    }

    fn short_name(path: &Path) -> Option<String> {
        use windows::Win32::Storage::FileSystem::GetShortPathNameW;
        let mut buffer = [0u16; 600];
        let length =
            unsafe { GetShortPathNameW(&HSTRING::from(path.as_os_str()), Some(&mut buffer)) };
        (length > 0).then(|| String::from_utf16_lossy(&buffer[..length as usize]))
    }

    #[test]
    fn protected_places_are_refused_however_they_are_spelled() {
        let (temp, guard) = guarded();
        let own = temp.path("Own");
        let mut spellings = vec![
            own.clone(),
            format!("{own}\\"),
            format!("{own}\\rules.json"),
            format!("{own}\\new file.txt"),
            format!("{own}\\deeper\\new file.txt"),
            own.to_uppercase(),
            own.to_lowercase().replace('\\', "/"),
        ];
        // The short name Windows makes for long ones, such as ANYGUI~1.
        fs::create_dir(temp.0.join("Own").join("a long folder name")).unwrap();
        spellings.extend(short_name(&temp.0.join("Own").join("a long folder name")));
        spellings.extend(short_name(&temp.0).map(|short| format!("{short}\\Own\\rules.json")));
        for spelling in spellings {
            let refused = guard.resolve(&spelling);
            assert!(refused.is_err(), "{spelling} got through");
            assert!(refused.unwrap_err().to_string().contains("does not touch"));
        }
        assert!(guard.resolve(&temp.path("notes.txt")).is_ok());
        assert!(guard.resolve(&temp.path("Owner")).is_ok());
        assert!(guard.resolve(&temp.path("console.txt")).is_ok());
        assert!(guard.resolve(&temp.path("com10.log")).is_ok());
    }

    #[test]
    fn links_into_protected_places_are_refused() {
        let (temp, guard) = guarded();
        let (junction, own) = (temp.path("shortcut"), temp.path("Own"));
        let made = Command::new("cmd")
            .args(["/c", "mklink", "/J", &junction, &own])
            .output();
        assert!(made.unwrap().status.success());
        assert!(guard.resolve(&junction).is_err());
        assert!(guard.resolve(&format!("{junction}\\rules.json")).is_err());
        assert!(guard.resolve(&format!("{junction}\\new.txt")).is_err());

        // Another name for the same file.
        let twin = temp.0.join("twin.json");
        fs::hard_link(temp.0.join("Own").join("rules.json"), &twin).unwrap();
        assert!(guard.resolve(&twin.display().to_string()).is_err());
        fs::remove_dir(&junction).unwrap();
    }

    #[test]
    fn odd_spellings_are_refused_outright() {
        let (temp, guard) = guarded();
        let base = temp.path("");
        for spelling in [
            format!("{base}Own.\\rules.json"),
            format!("{base}Own \\rules.json"),
            format!("{base}sub\\..\\Own\\rules.json"),
            format!("{base}.\\Own"),
            format!("{base}notes.txt:hidden"),
            format!("{base}Own::$INDEX_ALLOCATION"),
            format!("\\\\?\\{base}Own\\rules.json"),
            format!("\\\\.\\{base}Own\\rules.json"),
            "Own\\rules.json".into(),
            "\\Own\\rules.json".into(),
            "C:rules.json".into(),
            format!("{base}no\u{202e}tes.txt"),
            format!("{base}notes.txt\nC:\\other"),
            format!("{base}NUL"),
            format!("{base}con.txt"),
            format!("{base}sub\\Com1"),
            String::new(),
        ] {
            assert!(
                guard.resolve(&spelling).is_err(),
                "{spelling:?} got through"
            );
        }
    }

    #[test]
    fn the_same_disk_under_another_name_is_refused() {
        let (temp, guard) = guarded();
        // The hidden share every drive has. Only reachable for some accounts;
        // where it is not, the path fails anyway.
        let own = temp.path("Own").replacen(':', "$", 1);
        assert!(
            guard
                .resolve(&format!(r"\\localhost\{own}\rules.json"))
                .is_err()
        );
        assert!(
            guard
                .resolve(&format!(r"\\127.0.0.1\{own}\rules.json"))
                .is_err()
        );
    }

    #[test]
    fn a_folder_that_holds_a_protected_place_stays_whole() {
        let (temp, guard) = guarded();
        let all = temp.0.display().to_string();
        assert!(guard.resolve(&all).is_ok(), "it may be listed");
        let refused = guard.resolve_whole(&all).unwrap_err().to_string();
        assert!(refused.contains("stays as it is"), "{refused}");
        assert!(guard.resolve_whole(&temp.path("notes.txt")).is_ok());
    }

    #[test]
    fn the_real_guard_covers_anyguide_and_saved_passwords() {
        let guard = Guard::new();
        let local = std::env::var("LOCALAPPDATA").unwrap();
        let roaming = std::env::var("APPDATA").unwrap();
        for path in [
            format!(r"{local}\AnyGuide\config.json"),
            format!(r"{local}\anyguide\maps.db"),
            format!(r"{local}\Microsoft\Credentials\x"),
            format!(r"{roaming}\Microsoft\Protect"),
            std::env::current_exe().unwrap().display().to_string(),
        ] {
            assert!(guard.resolve(&path).is_err(), "{path} got through");
        }
        assert!(guard.resolve_whole(&local).is_err());
    }

    #[test]
    fn searching_skips_protected_folders() {
        let (temp, guard) = guarded();
        let found = find_files(&guard, &temp.0.display().to_string(), "*.json").unwrap();
        assert!(found.starts_with("Nothing"), "{found}");
        let found = find_files(&guard, &temp.0.display().to_string(), "NOTES").unwrap();
        assert_eq!(found, temp.path("notes.txt"));
    }

    #[test]
    fn patterns_match_like_in_windows() {
        assert!(matches("*.txt", "notes.txt") && matches("n?tes*", "notes.txt"));
        assert!(matches("report", "annual report 2024.docx"));
        assert!(!matches("*.txt", "notes.txt.bak") && !matches("?", "ab"));
        assert!(matches("*", "") && matches("*a*b*", "xaxbx"));
    }

    #[test]
    fn listing_and_reading_say_when_they_cut_off() {
        let temp = Temp::new();
        let guard = Guard::of([]);
        for n in 0..MAX_LISTED + 5 {
            fs::write(temp.0.join(format!("f{n}.txt")), "x").unwrap();
        }
        fs::create_dir(temp.0.join("zz folder")).unwrap();
        let listed = list_folder(&guard, &temp.0.display().to_string()).unwrap();
        assert!(listed.contains("holds 206 things") && listed.contains("Only the first 200"));
        assert!(listed.lines().nth(1).unwrap().starts_with("zz folder\\"));

        let big = temp.0.join("big.txt");
        fs::write(&big, "é".repeat(MAX_READ as usize)).unwrap();
        let text = read_file(&big).unwrap();
        assert!(
            text.contains("[Cut off: this is the first 97 KB of 195 KB.]"),
            "{}",
            &text[text.len() - 80..]
        );
    }

    #[test]
    fn only_text_is_read() {
        let temp = Temp::new();
        let picture = temp.0.join("picture.png");
        fs::write(&picture, [0x89, b'P', b'N', b'G', 0, 1, 2, 0xFF]).unwrap();
        let refused = read_file(&picture).unwrap_err().to_string();
        assert!(refused.contains("not a text file") && refused.contains(&temp.path("picture.png")));

        let old = temp.0.join("old.txt");
        let wide: Vec<u8> = "\u{FEFF}héllo"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        fs::write(&old, wide).unwrap();
        assert_eq!(read_file(&old).unwrap(), "héllo");
    }

    #[test]
    fn moving_and_copying_never_overwrite() {
        let temp = Temp::new();
        let (a, b) = (temp.0.join("a.txt"), temp.0.join("b.txt"));
        fs::write(&a, "one").unwrap();
        fs::write(&b, "two").unwrap();
        assert!(move_path(&a, &b).is_err() && copy_path(&a, &b).is_err());
        assert_eq!(fs::read_to_string(&b).unwrap(), "two");

        let folder = temp.0.join("folder");
        fs::create_dir(&folder).unwrap();
        move_path(&a, &folder.join("a.txt")).unwrap();
        copy_path(&folder, &temp.0.join("copy")).unwrap();
        assert_eq!(
            fs::read_to_string(temp.0.join("copy").join("a.txt")).unwrap(),
            "one"
        );
        assert!(copy_path(&folder, &folder.join("inside")).is_err());
    }

    #[test]
    fn nothing_is_deleted_that_the_bin_would_not_keep() {
        let temp = Temp::new();
        let file = temp.0.join("small.txt");
        fs::write(&file, "x".repeat(3000)).unwrap();
        // Only looks at the settings of the bin.
        check_bin(&file).unwrap();
        assert!(fits(&temp.0, 1 << 20) && !fits(&temp.0, 2000));
        let far = check_bin(Path::new(r"\\server\share\file.txt"))
            .unwrap_err()
            .to_string();
        assert!(far.contains("no Recycle Bin") && far.contains(r"\\server\share\file.txt"));
        let gone = recycle(&temp.0.join("never was.txt"))
            .unwrap_err()
            .to_string();
        assert!(gone.contains("does not exist"), "{gone}");
    }

    #[test]
    fn files_that_hold_keys_are_recognised() {
        for secret in [
            r"C:\Users\Ann\.ssh\id_ed25519",
            r"C:\Users\Ann\.SSH\config",
            r"C:\work\site\.env",
            r"C:\work\site\.env.production",
            r"C:\work\server.PEM",
            r"C:\Users\Ann\Documents\passwords.kdbx",
        ] {
            assert!(looks_secret(Path::new(secret)), "{secret}");
        }
        for plain in [
            r"C:\Users\Ann\notes.txt",
            r"C:\work\environment.md",
            r"C:\keys\list.txt",
        ] {
            assert!(!looks_secret(Path::new(plain)), "{plain}");
        }
    }

    /// Puts one small file in the real Recycle Bin, so it is not run every time:
    /// `cargo test recycle -- --ignored`.
    #[test]
    #[ignore = "adds a file to the Recycle Bin"]
    fn deleting_goes_to_the_recycle_bin() {
        let temp = Temp::new();
        let file = temp.0.join("anyguide recycle test.txt");
        fs::write(&file, "safe to remove").unwrap();
        let before = bin_count();
        recycle(&file).unwrap();
        assert!(!file.exists());
        assert_eq!(bin_count(), before + 1, "it was deleted for good");
        assert!(recycle(&file).is_err());
    }

    fn bin_count() -> i64 {
        let mut info = SHQUERYRBINFO {
            cbSize: size_of::<SHQUERYRBINFO>() as u32,
            ..Default::default()
        };
        unsafe { SHQueryRecycleBinW(None, &mut info) }.unwrap();
        info.i64NumItems
    }
}
