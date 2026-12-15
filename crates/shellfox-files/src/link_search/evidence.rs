//! What the text around a link says about where its file is.
use super::{existing, is_absolute, walk::Search, LinkPath, LinkResolution, LINK_CHOICES};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

/// Bounds the existence checks made for folders the text mentions.
const MENTIONED_CHECKS: usize = 256;

pub(super) struct Evidence {
    /// Path-like tokens, nearest line first.
    paths: Vec<String>,
    /// Lowercase words, which include each folder name of every path.
    words: HashSet<String>,
}

impl Evidence {
    pub fn read(context: &[String]) -> Self {
        let mut paths = Vec::new();
        let mut words = HashSet::new();
        for line in context {
            for token in line.split(separator) {
                let token = clean(token);
                if token.contains(['/', '\\']) && !token.contains("://") {
                    paths.push(token.to_owned());
                }
            }
            for word in line.split(|c: char| !(c.is_alphanumeric() || "_-.".contains(c))) {
                let word = word.trim_matches('.');
                if word.chars().nth(1).is_some() {
                    words.insert(word.to_lowercase());
                }
            }
        }
        Self { paths, words }
    }

    /// The link joined to a folder named nearby, such as `Directory: out/` above `a.png`.
    pub fn mentioned_folder(
        &self,
        link: &LinkPath,
        bases: &[PathBuf],
        home: Option<&Path>,
    ) -> Option<String> {
        let mut checks = 0;
        for token in &self.paths {
            for folder in folders(token) {
                for base in anchors(folder, bases, home) {
                    if checks == MENTIONED_CHECKS {
                        return None;
                    }
                    checks += 1;
                    if let Some(path) = existing(&link.join(&base)) {
                        return Some(path);
                    }
                }
            }
        }
        None
    }

    /// One match, or the one whose folders the text names most; otherwise a short list.
    pub fn choose(&self, link: &LinkPath, search: Search) -> LinkResolution {
        let mut ranked: Vec<(usize, usize, String)> = search
            .matches
            .iter()
            .filter_map(|(path, root)| {
                let text = path.to_str()?.to_owned();
                let folders = path.parent()?.strip_prefix(root).ok()?;
                let own = link.folders().len();
                let names: Vec<_> = folders.iter().filter_map(|name| name.to_str()).collect();
                let names = &names[..names.len().saturating_sub(own)];
                let score = names
                    .iter()
                    .filter(|name| self.words.contains(&name.to_lowercase()))
                    .count();
                Some((score, names.len(), text))
            })
            .collect();
        ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        match ranked.as_slice() {
            [] => LinkResolution::Missing,
            [(_, _, only)] if search.complete => LinkResolution::Found { path: only.clone() },
            [(best, _, path), (next, ..), ..] if *best > *next => {
                LinkResolution::Found { path: path.clone() }
            }
            [(best, _, path)] if *best > 0 => LinkResolution::Found { path: path.clone() },
            _ => LinkResolution::Choices {
                paths: ranked
                    .into_iter()
                    .take(LINK_CHOICES)
                    .map(|(.., path)| path)
                    .collect(),
            },
        }
    }
}

fn separator(c: char) -> bool {
    c.is_whitespace() || "<>\"'`|=()[]{};,*│┃║┆┇┊┋╎╏".contains(c)
}

/// Strips sentence punctuation and a `:line:column` suffix.
fn clean(token: &str) -> &str {
    let token = token.trim_end_matches(['.', '!', '?']);
    let bare = token.trim_end_matches(|c: char| c.is_ascii_digit() || c == ':');
    if bare.len() < token.len() && token[bare.len()..].starts_with(':') {
        bare
    } else {
        token.trim_end_matches(':')
    }
}

/// A mentioned path may be the folder itself or a file inside it.
fn folders(token: &str) -> impl Iterator<Item = &str> {
    let parent = (!token.ends_with(['/', '\\']))
        .then(|| token.rsplit_once(['/', '\\']).map(|(parent, _)| parent))
        .flatten()
        .filter(|parent| !parent.is_empty());
    std::iter::once(token).chain(parent)
}

/// Absolute folders stand alone; relative ones are tried under each base and home.
fn anchors(folder: &str, bases: &[PathBuf], home: Option<&Path>) -> Vec<PathBuf> {
    if let Some(rest) = folder
        .strip_prefix("~/")
        .or_else(|| folder.strip_prefix("~\\"))
    {
        return home.map(|home| home.join(rest)).into_iter().collect();
    }
    if is_absolute(folder) {
        return vec![PathBuf::from(folder)];
    }
    bases
        .iter()
        .map(PathBuf::as_path)
        .chain(home)
        .map(|base| base.join(folder))
        .collect()
}
