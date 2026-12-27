//! Reading `index.json`. A project, version or takedown that breaks a rule is
//! left out with its reason and the rest still loads; a document that is no
//! index at all, too new or too big fails as a whole.

use anyhow::{bail, ensure, Context, Result};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};

use super::semver::Range;
use super::{
    names, ContentKind, Endpoints, Index, Project, RemoteFile, Requirement, Revoked, Skipped,
    Version, MAX_FILE_BYTES, SCHEMA,
};

pub(super) const MAX_INDEX_BYTES: usize = 16 << 20;
const MAX_SEPARATORS: usize = 1 << 20;
const MAX_PROJECTS: usize = 4096;
const MAX_REVOKED: usize = 16_384;
const MAX_VERSIONS: usize = 65_536;
const MAX_REQUIREMENTS: usize = 65_536;
const MAX_PROJECT_VERSIONS: usize = 2048;
const MAX_VERSION_REQUIREMENTS: usize = 1024;
const MAX_SCREENSHOTS: usize = 8;
const MAX_FIELD_BYTES: usize = 256;
const GITHUB: &str = "https://github.com/";
const REGISTRY_FILES: &str = "https://github.com/horizon-rust/horizon-mods/releases/download/";

/// The index needs a newer launcher; a saved copy doesn't make up for that.
#[derive(Debug)]
pub(super) struct NewerSchema(u64);

impl std::fmt::Display for NewerSchema {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "The Horizon index uses a newer format (schema {}). Update FolaMC to browse it.",
            self.0
        )
    }
}

impl std::error::Error for NewerSchema {}

impl Index {
    /// Reads and checks an index.
    pub fn parse(text: &str) -> Result<Index> {
        ensure!(text.len() <= MAX_INDEX_BYTES, "the Horizon index is too big");
        ensure!(
            count_separators(text) <= MAX_SEPARATORS,
            "the Horizon index holds too many entries"
        );
        let mut root: Map<String, Value> =
            serde_json::from_str(text).context("the Horizon index could not be read")?;
        check_schema(&root)?;

        let mut skipped = Vec::new();
        let raw_projects = take_list(&mut root, "projects")?;
        let raw_revoked = take_list(&mut root, "revoked")?;
        ensure!(
            raw_projects.len() <= MAX_PROJECTS && raw_revoked.len() <= MAX_REVOKED,
            "the Horizon index lists too many projects"
        );
        let projects = read_projects(raw_projects, &mut skipped)?;
        let projects = drop_unmet_requirements(projects, &mut skipped);
        Ok(Index {
            generated: text_of(&Value::Object(root), "generated"),
            projects,
            revoked: read_revoked(raw_revoked, &mut skipped),
            skipped,
            endpoints: Endpoints::default(),
        })
    }
}

/// Commas outside strings: bounds the values the JSON reader will allocate.
fn count_separators(text: &str) -> usize {
    let (mut count, mut in_string, mut escaped) = (0, false, false);
    for byte in text.bytes() {
        match byte {
            _ if escaped => escaped = false,
            b'\\' if in_string => escaped = true,
            b'"' => in_string = !in_string,
            b',' if !in_string => count += 1,
            _ => {}
        }
    }
    count
}

fn check_schema(root: &Map<String, Value>) -> Result<()> {
    let schema = root
        .get("schema")
        .and_then(Value::as_u64)
        .context("the Horizon index has no schema number")?;
    if schema > u64::from(SCHEMA) {
        return Err(NewerSchema(schema).into());
    }
    Ok(())
}

fn take_list(root: &mut Map<String, Value>, key: &str) -> Result<Vec<Value>> {
    match root.remove(key) {
        None => Ok(Vec::new()),
        Some(Value::Array(list)) => Ok(list),
        Some(_) => bail!("the Horizon index could not be read: {key} is not a list"),
    }
}

fn text_of(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn read<T: DeserializeOwned>(value: Value) -> Result<T> {
    Ok(serde_json::from_value(value)?)
}

fn read_projects(raw: Vec<Value>, skipped: &mut Vec<Skipped>) -> Result<Vec<Project>> {
    let mut listed: HashMap<String, usize> = HashMap::new();
    for value in &raw {
        *listed.entry(text_of(value, "id")).or_default() += 1;
    }
    let (mut projects, mut versions, mut requirements) = (Vec::new(), 0, 0);
    for value in raw {
        // New kinds can appear without a new schema: they are not errors.
        let kind = value.get("kind").and_then(Value::as_str);
        if kind.is_some_and(|kind| ContentKind::from_name(kind).is_none()) {
            continue;
        }
        let id = text_of(&value, "id");
        let result = if listed.get(&id).copied().unwrap_or(0) > 1 {
            Err(anyhow::anyhow!("listed twice"))
        } else {
            read_project(value, skipped)
        };
        match result {
            Ok(project) => {
                versions += project.versions.len();
                requirements += project
                    .versions
                    .iter()
                    .map(|v| v.requires.len() + v.dependencies.len())
                    .sum::<usize>();
                projects.push(project);
            }
            Err(e) => skipped.push(skip(&id, None, &e)),
        }
    }
    ensure!(
        versions <= MAX_VERSIONS && requirements <= MAX_REQUIREMENTS,
        "the Horizon index lists too many versions"
    );
    Ok(projects)
}

fn skip(id: &str, version: Option<&str>, reason: &anyhow::Error) -> Skipped {
    Skipped {
        id: id.to_owned(),
        version: version.map(str::to_owned),
        reason: format!("{reason:#}"),
    }
}

fn read_project(mut value: Value, skipped: &mut Vec<Skipped>) -> Result<Project> {
    let raw_versions = match value.get_mut("versions").map(Value::take) {
        Some(Value::Array(list)) => list,
        _ => bail!("has no versions"),
    };
    ensure!(raw_versions.len() <= MAX_PROJECT_VERSIONS, "has too many versions");
    let head: Project = read(value)?;
    check_project(&head)?;

    let mut seen = HashSet::new();
    let mut versions = Vec::new();
    for raw in raw_versions {
        let label = text_of(&raw, "version");
        let checked = read(raw).and_then(|version: Version| {
            ensure!(seen.insert(version.version.clone()), "the version is listed twice");
            check_version(&head, &version)?;
            Ok(version)
        });
        match checked {
            Ok(version) => versions.push(version),
            Err(e) => skipped.push(skip(&head.id, Some(&label), &e)),
        }
    }
    ensure!(!versions.is_empty(), "has no usable version");
    let newest = versions.iter().map(|v| v.published.as_str()).max().unwrap_or_default();
    let updated = if head.updated.is_empty() { newest.to_owned() } else { head.updated.clone() };
    Ok(Project { updated, versions, ..head })
}

fn check_project(project: &Project) -> Result<()> {
    ensure!(names::is_id(&project.id), "the id is not allowed");
    ensure!(
        !project.name.trim().is_empty() && !project.license.trim().is_empty(),
        "needs a name and a licence"
    );
    ensure!(project.screenshots.len() <= MAX_SCREENSHOTS, "has too many screenshots");
    check_https(&project.source)?;
    for url in project.icon.iter().chain(&project.screenshots) {
        check_https(url)?;
    }
    if let Some(key) = &project.key {
        minisign_verify::PublicKey::from_base64(key.trim())
            .map_err(|e| anyhow::anyhow!("the signing key can't be read: {e}"))?;
    }
    Ok(())
}

fn check_version(project: &Project, version: &Version) -> Result<()> {
    ensure!(!version.version.trim().is_empty(), "the version has no name");
    ensure!(
        version.requires.len() + version.dependencies.len() <= MAX_VERSION_REQUIREMENTS,
        "has too many requirements"
    );
    let fields = version
        .requires
        .iter()
        .chain(&version.dependencies)
        .flat_map(|r| [&r.id, &r.version, &r.sha256])
        .chain([&version.version]);
    ensure!(
        fields.into_iter().all(|field| field.len() <= MAX_FIELD_BYTES),
        "a version field is too long"
    );
    check_file_entry(project, version)
}

fn check_file_entry(project: &Project, version: &Version) -> Result<()> {
    let file = &version.file;
    let extension = format!(".{}", project.kind.extension());
    ensure!(
        names::is_plain_file(&file.name) && file.name.ends_with(&extension),
        "{:?} is not a file name for a {}",
        file.name,
        project.kind.label().to_lowercase()
    );
    check_file_url(project, version, file)?;
    ensure!(names::is_sha256(&file.sha256), "the file's hash is not a SHA-256");
    ensure!(
        (1..=MAX_FILE_BYTES).contains(&file.size),
        "the file's size is not between 1 byte and {} MiB",
        MAX_FILE_BYTES >> 20
    );
    match (&project.key, &file.signature) {
        (Some(_), None) => bail!("the file is unsigned, but the project has a key"),
        (None, Some(_)) => bail!("the file is signed, but the project has no key"),
        (Some(_), Some(signature)) => minisign_verify::Signature::decode(signature)
            .map(|_| ())
            .map_err(|e| anyhow::anyhow!("the signature can't be read: {e}")),
        (None, None) => Ok(()),
    }
}

/// Files come from the registry's own releases, or from a release of the
/// GitHub repository the project names as its source.
fn check_file_url(project: &Project, version: &Version, file: &RemoteFile) -> Result<()> {
    let registry = format!("{REGISTRY_FILES}{}-{}/{}", project.id, version.version, file.name);
    if file.url == registry {
        return Ok(());
    }
    let own = file.url.strip_prefix(GITHUB).is_some_and(|rest| {
        let parts: Vec<&str> = rest.split('/').collect();
        matches!(parts[..], [owner, repo, "releases", "download", tag, name]
            if [owner, repo, tag, name].iter().all(|part| is_url_part(part))
                && name == file.name
                && is_source_repo(&project.source, owner, repo))
    });
    ensure!(own, "{:?} is not where the index keeps its files", file.url);
    Ok(())
}

fn is_url_part(part: &str) -> bool {
    !matches!(part, "" | "." | "..")
        && part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.+%".contains(&b))
}

fn is_source_repo(source: &str, owner: &str, repo: &str) -> bool {
    let mut parts = source.strip_prefix(GITHUB).unwrap_or_default().split('/');
    let same = |part: Option<&str>, want: &str| {
        part.is_some_and(|part| part.trim_end_matches(".git").eq_ignore_ascii_case(want))
    };
    same(parts.next(), owner) && same(parts.next(), repo)
}

fn check_https(url: &str) -> Result<()> {
    let host = url.strip_prefix("https://").unwrap_or_default();
    ensure!(
        !host.is_empty() && !url.chars().any(|c| c.is_whitespace() || c.is_control()),
        "{url:?} is not an https:// address"
    );
    Ok(())
}

fn read_revoked(raw: Vec<Value>, skipped: &mut Vec<Skipped>) -> Vec<Revoked> {
    let mut revoked = Vec::new();
    for value in raw {
        let id = text_of(&value, "id");
        let entry = read(value).and_then(|entry: Revoked| {
            let hash = entry.sha256.as_deref();
            ensure!(hash.map_or(true, names::is_sha256), "the hash is not a SHA-256");
            Ok(entry)
        });
        match entry {
            Ok(entry) => revoked.push(entry),
            Err(e) => skipped.push(skip(&id, None, &e)),
        }
    }
    revoked
}

/// Leaves out versions that need something the index doesn't have, until
/// every remaining requirement can be met.
fn drop_unmet_requirements(mut projects: Vec<Project>, skipped: &mut Vec<Skipped>) -> Vec<Project> {
    loop {
        let unmet = unmet_requirements(&projects);
        if unmet.is_empty() {
            return projects;
        }
        projects = projects
            .into_iter()
            .filter_map(|project| {
                let mut versions = project.versions.clone();
                versions.retain(|v| !unmet.contains_key(&(project.id.clone(), v.version.clone())));
                (!versions.is_empty()).then_some(Project { versions, ..project })
            })
            .collect();
        skipped.extend(unmet.into_iter().map(|((id, version), reason)| Skipped {
            id,
            version: Some(version),
            reason,
        }));
    }
}

type VersionKey = (String, String);

fn unmet_requirements(projects: &[Project]) -> HashMap<VersionKey, String> {
    let by_id: HashMap<&str, &Project> = projects.iter().map(|p| (p.id.as_str(), p)).collect();
    let mut unmet = HashMap::new();
    for project in projects {
        for version in &project.versions {
            let missing = version
                .requires
                .iter()
                .chain(&version.dependencies)
                .find(|need| !by_id.get(need.id.as_str()).is_some_and(|p| offers(p, need)));
            if let Some(need) = missing {
                let reason = format!("needs {} {}, which is not in the index", need.id, need.version);
                unmet.insert((project.id.clone(), version.version.clone()), reason);
            }
        }
    }
    unmet
}

fn offers(project: &Project, need: &Requirement) -> bool {
    match check_requirement(need) {
        Some(check) => project.versions.iter().any(check),
        None => false,
    }
}

/// Whether a version satisfies `need`; None when its range can't be read.
pub(crate) fn check_requirement(need: &Requirement) -> Option<Box<dyn Fn(&Version) -> bool + '_>> {
    if !need.sha256.is_empty() {
        return Some(Box::new(|v| {
            v.version == need.version && v.file.sha256 == need.sha256
        }));
    }
    let range = Range::parse(&need.version)?;
    Some(Box::new(move |v| range.matches(&v.version)))
}
