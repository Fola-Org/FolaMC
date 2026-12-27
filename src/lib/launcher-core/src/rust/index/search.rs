//! Browsing the index: search, categories, sorting and paging.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use super::{Index, Project, Provider};
use crate::java::catalog::CatalogKind;

/// The order of a result list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortBy {
    #[default]
    Downloads,
    Updated,
    Name,
}

impl SortBy {
    pub const ALL: [SortBy; 3] = [SortBy::Downloads, SortBy::Updated, SortBy::Name];

    pub fn label(self) -> &'static str {
        match self {
            SortBy::Downloads => "Downloads",
            SortBy::Updated => "Recently updated",
            SortBy::Name => "Name",
        }
    }
}

/// What to list. Mods include native mods, shaders both shader formats.
#[derive(Clone, Debug)]
pub struct SearchQuery {
    pub kind: CatalogKind,
    /// Every word must appear in the name, id, summary, authors,
    /// categories or tags.
    pub text: String,
    pub category: Option<String>,
    /// Only what installs for this Minecraft version. None: everything.
    pub game_version: Option<String>,
    pub sort: SortBy,
    pub offset: usize,
    pub limit: usize,
}

impl SearchQuery {
    pub fn new(kind: CatalogKind) -> Self {
        Self {
            kind,
            text: String::new(),
            category: None,
            game_version: None,
            sort: SortBy::default(),
            offset: 0,
            limit: 20,
        }
    }
}

/// One result, with the fields of `java::catalog::CatalogItem`.
#[derive(Clone, Debug)]
pub struct HorizonItem {
    pub id: String,
    pub provider: Provider,
    pub kind: CatalogKind,
    pub title: String,
    pub author: String,
    pub description: String,
    pub icon_url: Option<String>,
    pub downloads: u64,
    /// GitHub stars.
    pub follows: u64,
    pub categories: Vec<String>,
    /// The Minecraft versions it has files for, newest file first.
    pub versions: Vec<String>,
    pub url: String,
    pub created_at: String,
    pub updated_at: String,
    /// Built into the game with full access to the computer: warn first.
    pub native: bool,
    pub signed: bool,
    /// The version to install for the query's Minecraft version.
    pub install_version: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct SearchPage {
    pub items: Vec<HorizonItem>,
    /// Matches on all pages.
    pub total: usize,
    pub next_offset: Option<usize>,
}

impl Index {
    pub fn search(&self, query: &SearchQuery) -> SearchPage {
        let words: Vec<String> =
            query.text.to_lowercase().split_whitespace().map(str::to_owned).collect();
        let mut found: Vec<(&Project, Option<String>)> = self
            .projects
            .iter()
            .filter(|p| p.kind.catalog_kind() == query.kind)
            .filter(|p| query.category.as_ref().map_or(true, |c| p.categories.contains(c)))
            .filter(|p| matches_words(p, &words))
            .filter_map(|p| match &query.game_version {
                None => Some((p, None)),
                Some(game) => self.newest_for(p, game).map(|v| (p, Some(v.version.clone()))),
            })
            .collect();
        sort(&mut found, query.sort);

        let total = found.len();
        let items: Vec<HorizonItem> = found
            .into_iter()
            .skip(query.offset)
            .take(query.limit)
            .map(|(project, version)| item(project, version))
            .collect();
        let next = query.offset.saturating_add(items.len());
        SearchPage { next_offset: (!items.is_empty() && next < total).then_some(next), items, total }
    }

    /// The categories a kind's projects use, with how many use each.
    pub fn categories(&self, kind: CatalogKind) -> Vec<(String, usize)> {
        let mut counts = BTreeMap::new();
        let projects = self.projects.iter().filter(|p| p.kind.catalog_kind() == kind);
        for category in projects.flat_map(|p| &p.categories) {
            *counts.entry(category.clone()).or_insert(0) += 1;
        }
        counts.into_iter().collect()
    }
}

fn matches_words(project: &Project, words: &[String]) -> bool {
    if words.is_empty() {
        return true;
    }
    let fields = [&project.name, &project.id, &project.summary];
    let text = fields
        .into_iter()
        .chain(&project.authors)
        .chain(&project.categories)
        .chain(&project.tags)
        .map(|field| field.to_lowercase())
        .collect::<Vec<_>>()
        .join("\n");
    words.iter().all(|word| text.contains(word.as_str()))
}

fn sort(found: &mut [(&Project, Option<String>)], by: SortBy) {
    found.sort_by_cached_key(|(p, _)| (p.name.to_lowercase(), p.id.clone()));
    match by {
        SortBy::Name => {}
        SortBy::Downloads => found.sort_by_key(|(p, _)| Reverse(p.downloads)),
        SortBy::Updated => found.sort_by(|(a, _), (b, _)| b.updated.cmp(&a.updated)),
    }
}

fn item(project: &Project, install_version: Option<String>) -> HorizonItem {
    let mut versions: Vec<String> = Vec::new();
    for version in &project.versions {
        if !versions.contains(&version.game) {
            versions.push(version.game.clone());
        }
    }
    let first = project.versions.iter().map(|v| v.published.as_str()).filter(|d| !d.is_empty());
    HorizonItem {
        id: project.id.clone(),
        provider: Provider::Horizon,
        kind: project.kind.catalog_kind(),
        title: project.name.clone(),
        author: project.authors.join(", "),
        description: project.summary.clone(),
        icon_url: project.icon.clone(),
        downloads: project.downloads,
        follows: project.stars,
        categories: project.categories.clone(),
        versions,
        url: project.source.clone(),
        created_at: first.min().unwrap_or_default().to_owned(),
        updated_at: project.updated.clone(),
        native: project.is_native(),
        signed: project.is_signed(),
        install_version,
    }
}
