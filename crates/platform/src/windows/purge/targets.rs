//! Validate the entire user selection before dispatch, including retries and shell fallback.
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use arke_core::path::{key, unverbatim, verbatim};

use crate::error::PlatformError;

fn protected() -> &'static HashSet<String> {
    static DIRS: LazyLock<HashSet<String>> = LazyLock::new(|| {
        let mut paths: Vec<PathBuf> = [
            "USERPROFILE",
            "SystemRoot",
            "windir",
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramW6432",
            "ProgramData",
        ]
        .iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .collect();
        if let Some(root) = std::env::var_os("SystemRoot") {
            let root = Path::new(&root);
            paths.extend(["System32", "SysWOW64", "WinSxS", "servicing"].map(|p| root.join(p)));
        }
        paths.iter().map(|p| key(p)).collect()
    });
    &DIRS
}

fn forbidden(path: &Path) -> bool {
    if !path.is_absolute()
        || path.file_name().is_none()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        return true;
    }
    if super::super::fast_recycle::drive_root(path).is_none() {
        return false;
    }
    let name = path.file_name().unwrap_or_default();
    if path.parent().is_some_and(|p| p.parent().is_none())
        && (name.eq_ignore_ascii_case("$Recycle.Bin")
            || name.eq_ignore_ascii_case("System Volume Information"))
    {
        return true;
    }
    if protected().contains(&key(path)) {
        return true;
    }
    // A DOS short name can be another spelling of a protected directory. Never resolve
    // the final component if it is itself a link: only the link would be removed.
    path.as_os_str().as_encoded_bytes().contains(&b'~')
        && std::fs::symlink_metadata(verbatim(path))
            .is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
        && std::fs::canonicalize(verbatim(path))
            .is_ok_and(|p| protected().contains(&key(&unverbatim(&p))))
}

pub(crate) fn validate(paths: &[PathBuf]) -> Result<(), PlatformError> {
    for path in paths {
        if forbidden(path) {
            return Err(std::io::Error::from_raw_os_error(5).into());
        }
    }
    Ok(())
}

/// Exact names only: different hard links and case-sensitive siblings remain distinct.
/// Never collapse a child into a selected symlink or junction.
pub(super) fn unique(paths: &[PathBuf]) -> std::borrow::Cow<'_, [PathBuf]> {
    if paths.len() < 2 {
        return std::borrow::Cow::Borrowed(paths);
    }
    let selected: HashSet<_> = paths.iter().map(PathBuf::as_path).collect();
    let mut seen = HashSet::new();
    let mut directories = std::collections::HashMap::new();
    let mut out = Vec::new();
    for path in paths {
        let covered = !seen.insert(path)
            || path.ancestors().skip(1).any(|p| {
                selected.contains(p)
                    && *directories.entry(p).or_insert_with(|| {
                        std::fs::symlink_metadata(verbatim(p))
                            .is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
                    })
            });
        if !covered {
            out.push(path);
        }
    }
    if out.len() == paths.len() {
        std::borrow::Cow::Borrowed(paths)
    } else {
        std::borrow::Cow::Owned(out.into_iter().cloned().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guarded_targets_are_rejected_as_a_batch() {
        for path in [
            "",
            "relative",
            "C:/",
            "C:/$Recycle.Bin",
            "C:/System Volume Information",
            "C:/temp/../Windows",
            "//server/share/",
        ] {
            assert!(
                validate(&[PathBuf::from("C:/ok"), PathBuf::from(path)]).is_err(),
                "{path}"
            );
        }
        let profile = PathBuf::from(std::env::var_os("USERPROFILE").unwrap());
        assert!(forbidden(&profile));
        assert!(!forbidden(&profile.join("Documents")));
    }
}
