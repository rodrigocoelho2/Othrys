//! Explorador de ficheiros: só trabalha dentro das pastas de OTHRYS_FILE_ROOTS.
//! Cada caminho é resolvido (symlinks e `..` incluídos) e verificado antes de qualquer operação.

use std::{
    fs,
    io::Write,
    os::unix::fs::{chown, MetadataExt, PermissionsExt},
    path::{Component, Path, PathBuf},
};

use anyhow::{anyhow, bail, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use othrys_protocol::{FileEntry, FileOp, FileReply, MAX_FILE_BYTES};

#[derive(Clone)]
pub struct Files {
    roots: Vec<PathBuf>,
}

impl Files {
    pub fn new(roots: &[String]) -> Self {
        let roots = roots
            .iter()
            .filter_map(|r| match fs::canonicalize(r) {
                Ok(p) => Some(p),
                Err(e) => {
                    tracing::warn!("file root {r} ignored: {e}");
                    None
                }
            })
            .collect();
        Self { roots }
    }

    pub fn roots(&self) -> Vec<String> {
        self.roots.iter().map(|p| p.display().to_string()).collect()
    }

    fn inside(&self, p: &Path) -> bool {
        self.roots.iter().any(|r| p.starts_with(r))
    }

    fn is_root(&self, p: &Path) -> bool {
        self.roots.iter().any(|r| r == p)
    }

    /// Caminho absoluto, sem `..`, seguindo symlinks: para listar e ler.
    fn resolve_follow(&self, raw: &str) -> Result<PathBuf> {
        let p = absolute(raw)?;
        let canon = fs::canonicalize(&p).with_context(|| format!("{raw} not found"))?;
        if !self.inside(&canon) {
            bail!("{raw} is outside the allowed folders");
        }
        Ok(canon)
    }

    /// A própria entrada (sem seguir o último symlink): para escrever, criar, mudar o nome e apagar.
    fn resolve_entry(&self, raw: &str) -> Result<PathBuf> {
        let p = absolute(raw)?;
        let name = p.file_name().ok_or_else(|| anyhow!("invalid path"))?;
        let parent = p.parent().ok_or_else(|| anyhow!("invalid path"))?;
        let parent = fs::canonicalize(parent).with_context(|| format!("folder {} not found", parent.display()))?;
        let entry = parent.join(name);
        if !self.inside(&entry) || self.is_root(&entry) {
            bail!("{raw} is outside the allowed folders");
        }
        Ok(entry)
    }

    pub fn run(&self, op: FileOp) -> Result<FileReply> {
        if self.roots.is_empty() {
            bail!("file browser is off on this node (OTHRYS_FILE_ROOTS is empty)");
        }
        match op {
            FileOp::List { path } => self.list(&path),
            FileOp::Read { path } => {
                let p = self.resolve_follow(&path)?;
                let meta = fs::metadata(&p)?;
                if !meta.is_file() {
                    bail!("{path} is not a file");
                }
                if meta.len() > MAX_FILE_BYTES {
                    bail!("{path} is bigger than {} MB", MAX_FILE_BYTES / 1024 / 1024);
                }
                let bytes = fs::read(&p)?;
                Ok(FileReply::Content { path: p.display().to_string(), data: STANDARD.encode(bytes), size: meta.len(), mtime: meta.mtime() })
            }
            FileOp::Write { path, data, create_only } => {
                let bytes = STANDARD.decode(data).context("invalid base64")?;
                if bytes.len() as u64 > MAX_FILE_BYTES {
                    bail!("file is bigger than {} MB", MAX_FILE_BYTES / 1024 / 1024);
                }
                let p = self.resolve_entry(&path)?;
                write_atomic(&p, &bytes, create_only)?;
                Ok(FileReply::Done)
            }
            FileOp::Mkdir { path } => {
                let p = self.resolve_entry(&path)?;
                fs::create_dir(&p).with_context(|| format!("create {path}"))?;
                inherit_owner(&p)?;
                Ok(FileReply::Done)
            }
            FileOp::Rename { from, to } => {
                let a = self.resolve_entry(&from)?;
                let b = self.resolve_entry(&to)?;
                if fs::symlink_metadata(&b).is_ok() {
                    bail!("{to} already exists");
                }
                fs::rename(&a, &b).with_context(|| format!("rename {from}"))?;
                Ok(FileReply::Done)
            }
            FileOp::Delete { path } => {
                let p = self.resolve_entry(&path)?;
                let meta = fs::symlink_metadata(&p).with_context(|| format!("{path} not found"))?;
                if meta.is_dir() {
                    fs::remove_dir_all(&p)?;
                } else {
                    fs::remove_file(&p)?;
                }
                Ok(FileReply::Done)
            }
        }
    }

    fn list(&self, raw: &str) -> Result<FileReply> {
        let p = self.resolve_follow(raw)?;
        if !fs::metadata(&p)?.is_dir() {
            bail!("{raw} is not a folder");
        }
        let mut entries = Vec::new();
        for e in fs::read_dir(&p)? {
            let Ok(e) = e else { continue };
            let Ok(meta) = fs::symlink_metadata(e.path()) else { continue };
            let ft = meta.file_type();
            let kind = if ft.is_dir() { "dir" } else if ft.is_file() { "file" } else if ft.is_symlink() { "symlink" } else { "other" };
            entries.push(FileEntry {
                name: e.file_name().to_string_lossy().into_owned(),
                kind: kind.into(),
                size: meta.len(),
                mtime: meta.mtime(),
                mode: meta.permissions().mode() & 0o7777,
                target_is_dir: ft.is_symlink() && fs::metadata(e.path()).map(|m| m.is_dir()).unwrap_or(false),
            });
        }
        entries.sort_by(|a, b| {
            let da = a.kind == "dir" || a.target_is_dir;
            let db = b.kind == "dir" || b.target_is_dir;
            db.cmp(&da).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        let parent = (!self.is_root(&p)).then(|| p.parent().map(|x| x.display().to_string())).flatten();
        Ok(FileReply::Listing { path: p.display().to_string(), parent, entries })
    }
}

fn absolute(raw: &str) -> Result<PathBuf> {
    let p = Path::new(raw);
    if !p.is_absolute() {
        bail!("path must be absolute");
    }
    if p.components().any(|c| matches!(c, Component::ParentDir)) {
        bail!("`..` is not allowed in paths");
    }
    Ok(p.to_path_buf())
}

/// Escreve para um ficheiro temporário na mesma pasta e troca no fim, para nunca deixar um ficheiro a meio.
/// Mantém dono e permissões do ficheiro antigo; um ficheiro novo fica com o dono da pasta.
pub(crate) fn write_atomic(p: &Path, bytes: &[u8], create_only: bool) -> Result<()> {
    let old = fs::metadata(p).ok();
    if old.is_some() && create_only {
        bail!("{} already exists", p.display());
    }
    if old.as_ref().is_some_and(|m| m.is_dir()) {
        bail!("{} is a folder", p.display());
    }
    let dir = p.parent().ok_or_else(|| anyhow!("invalid path"))?;
    let tmp = dir.join(format!(".{}.othrys-tmp", p.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
    {
        let mut f = fs::File::create(&tmp).with_context(|| format!("write in {}", dir.display()))?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    match &old {
        Some(m) => {
            fs::set_permissions(&tmp, fs::Permissions::from_mode(m.permissions().mode()))?;
            let _ = chown(&tmp, Some(m.uid()), Some(m.gid()));
        }
        None => inherit_owner(&tmp)?,
    }
    if let Err(e) = fs::rename(&tmp, p) {
        let _ = fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

/// O agente corre como root; o que cria fica com o dono da pasta-mãe (ex.: Rodas), para continuares a editar pelo SMB.
fn inherit_owner(p: &Path) -> Result<()> {
    if let Some(parent) = p.parent() {
        if let Ok(m) = fs::metadata(parent) {
            let _ = chown(p, Some(m.uid()), Some(m.gid()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_inside_roots() {
        let base = std::env::temp_dir().join(format!("othrys-files-{}", std::process::id()));
        let root = base.join("root");
        let outside = base.join("outside");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret"), "x").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("escape")).unwrap();

        let f = Files::new(&[root.display().to_string()]);
        let r = |p: &Path| p.display().to_string();

        assert!(f.run(FileOp::List { path: r(&root) }).is_ok());
        assert!(f.run(FileOp::List { path: r(&outside) }).is_err());
        assert!(f.run(FileOp::Read { path: r(&root.join("escape/secret")) }).is_err());
        assert!(f.run(FileOp::List { path: format!("{}/sub/..", r(&root)) }).is_err());
        assert!(f.run(FileOp::Delete { path: r(&root) }).is_err());

        let file = r(&root.join("sub/a.txt"));
        f.run(FileOp::Write { path: file.clone(), data: STANDARD.encode("olá"), create_only: true }).unwrap();
        assert!(f.run(FileOp::Write { path: file.clone(), data: STANDARD.encode("x"), create_only: true }).is_err());
        match f.run(FileOp::Read { path: file.clone() }).unwrap() {
            FileReply::Content { data, .. } => assert_eq!(STANDARD.decode(data).unwrap(), "olá".as_bytes()),
            _ => panic!(),
        }
        f.run(FileOp::Rename { from: file.clone(), to: r(&root.join("sub/b.txt")) }).unwrap();
        // Apagar o symlink apaga só o link, não a pasta de fora.
        f.run(FileOp::Delete { path: r(&root.join("escape")) }).unwrap();
        assert!(outside.join("secret").exists());
        fs::remove_dir_all(&base).unwrap();
    }
}
