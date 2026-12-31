//! The same targets supply a custom command's visible name and its arguments. Drawing a
//! name only reads paths already in memory, even for a command that runs with a list file.

use std::path::{Path, PathBuf};

use arke_core::path::{shown_name, shown_text, split_hidden_extension};

pub(crate) struct CommandTargets<'a> {
    selected: &'a [(PathBuf, bool)],
    pub(crate) dir: &'a Path,
}

impl<'a> CommandTargets<'a> {
    pub(crate) fn new(selected: &'a [(PathBuf, bool)], here: Option<&'a Path>) -> Option<Self> {
        let dir = match selected.first() {
            Some((first, _)) => first.parent().unwrap_or(first),
            None => here?,
        };
        Some(Self { selected, dir })
    }

    /// On empty space the folder itself is the one item, as in File Explorer.
    pub(crate) fn items(&self) -> Vec<PathBuf> {
        if self.selected.is_empty() {
            vec![self.dir.to_owned()]
        } else {
            self.selected.iter().map(|(path, _)| path.clone()).collect()
        }
    }

    pub(crate) fn label(&self, template: &str) -> String {
        if !template.contains(['{', '}']) {
            return template.to_owned();
        }
        let (first, folder) = self
            .selected
            .first()
            .map_or((self.dir, true), |(path, folder)| (path.as_path(), *folder));
        let name = shown_name(first);
        let (stem, suffix) = if folder {
            (name.as_str(), "")
        } else {
            split_hidden_extension(&name)
        };
        let mut out = String::with_capacity(template.len());
        let mut rest = template;
        // Only scan the template. Braces in file names are data, and old labels may contain
        // arbitrary braces. Preserve those and allow doubled braces as in command lines.
        while let Some(at) = rest.find(['{', '}']) {
            out.push_str(&rest[..at]);
            let (brace, after) = rest[at..].split_at(1);
            rest = after;
            if let Some(tail) = rest.strip_prefix(brace) {
                out.push_str(brace);
                rest = tail;
                continue;
            }
            if brace == "}" {
                out.push('}');
                continue;
            }
            let Some(end) = rest.find(['{', '}']) else {
                out.push('{');
                break;
            };
            if rest.as_bytes()[end] == b'{' {
                out.push('{');
                continue;
            }
            match &rest[..end] {
                "name" => out.push_str(&name),
                "stem" => out.push_str(stem),
                "ext" => out.push_str(suffix.strip_prefix('.').unwrap_or(suffix)),
                "file" => out.push_str(&shown_text(first)),
                "dir" => out.push_str(&shown_text(self.dir)),
                "folder" => out.push_str(&shown_name(self.dir)),
                "count" => out.push_str(&self.selected.len().max(1).to_string()),
                "sources" => {
                    out.push_str(&name);
                    for (path, _) in self.selected.iter().skip(1).take(2) {
                        out.push_str(", ");
                        out.push_str(&shown_name(path));
                    }
                    if self.selected.len() > 3 {
                        out.push_str(", …");
                    }
                }
                _ => {
                    out.push('{');
                    out.push_str(&rest[..=end]);
                }
            }
            rest = &rest[end + 1..];
        }
        out.push_str(rest);
        // A label such as "{ext}" must still name a row on a folder or a file like README.
        if out.trim().is_empty() { name } else { out }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_expansion_is_plain_text_and_single_pass() {
        let path = Path::new("my files").join("文档 {count}.tar.GZ");
        let selected = [(path.clone(), false)];
        let targets = CommandTargets::new(&selected, Some(Path::new("elsewhere"))).unwrap();
        assert_eq!(targets.label("{file}"), path.display().to_string());
        assert_eq!(targets.label("{dir} / {folder}"), "my files / my files");
        assert_eq!(
            targets.label("{stem}.{ext} [{count}]"),
            "文档 {count}.tar.GZ [1]"
        );
        assert_eq!(
            targets.label("{{name}} {{{name}}}"),
            "{name} {文档 {count}.tar.GZ}"
        );
        assert_eq!(
            targets.label("Run {x} {list} %TEMP% } {"),
            "Run {x} {list} %TEMP% } {"
        );
    }

    #[test]
    fn names_follow_command_order_with_a_bounded_preview() {
        let selected = ["a.txt", "b", "c", "d"].map(|n| (PathBuf::from(n), false));
        let targets = CommandTargets::new(&selected, None).unwrap();
        assert_eq!(targets.label("{name} + {count}"), "a.txt + 4");
        assert_eq!(targets.label("{sources}"), "a.txt, b, c, …");
        assert_eq!(targets.items(), selected.map(|(p, _)| p));
    }

    #[test]
    fn folders_and_dotfiles_have_no_extension_or_empty_label() {
        let here = Path::new("parent").join("docs.v2");
        let background = CommandTargets::new(&[], Some(&here)).unwrap();
        assert_eq!(
            background.label("{stem}[{ext}] {count} {folder}"),
            "docs.v2[] 1 docs.v2"
        );
        assert_eq!(background.label("{file}"), background.label("{dir}"));
        assert_eq!(background.items(), [here.clone()]);
        for (item, folder) in [(here, true), (PathBuf::from(".gitignore"), false)] {
            let name = shown_name(&item);
            let selected = [(item, folder)];
            let targets = CommandTargets::new(&selected, None).unwrap();
            assert_eq!(targets.label("{stem}"), name);
            assert_eq!(targets.label("{ext}"), name);
            assert_eq!(targets.label("[{ext}]"), "[]");
        }
        assert!(CommandTargets::new(&[], None).is_none());
    }
}
