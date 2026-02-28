use std::fs;
use std::path::Path;

pub fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    if !src.is_dir() {
        return Err(format!(
            "source directory does not exist: {}",
            src.display()
        ));
    }

    if dst.exists() {
        fs::remove_dir_all(dst)
            .map_err(|e| format!("failed to clear destination {}: {}", dst.display(), e))?;
    }
    fs::create_dir_all(dst)
        .map_err(|e| format!("failed to create destination {}: {}", dst.display(), e))?;

    for entry in walkdir::WalkDir::new(src)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        let rel = entry
            .path()
            .strip_prefix(src)
            .map_err(|e| format!("path strip failed: {}", e))?;
        let target = dst.join(rel);

        if entry.file_type().is_dir() {
            fs::create_dir_all(&target)
                .map_err(|e| format!("failed to create dir {}: {}", target.display(), e))?;
        } else if entry.file_type().is_file() {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("failed to create parent {}: {}", parent.display(), e))?;
            }
            fs::copy(entry.path(), &target).map_err(|e| {
                format!(
                    "failed to copy {} -> {}: {}",
                    entry.path().display(),
                    target.display(),
                    e
                )
            })?;
        } else if entry.file_type().is_symlink() {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("failed to create parent {}: {}", parent.display(), e))?;
            }
            let link_target = fs::read_link(entry.path())
                .map_err(|e| format!("failed to read symlink {}: {}", entry.path().display(), e))?;
            std::os::unix::fs::symlink(&link_target, &target).map_err(|e| {
                format!(
                    "failed to create symlink {} -> {}: {}",
                    target.display(),
                    link_target.display(),
                    e
                )
            })?;
        }
    }

    Ok(())
}

pub fn dir_size_bytes(path: &Path) -> i64 {
    let mut total = 0i64;
    for entry in walkdir::WalkDir::new(path)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        if entry.file_type().is_file() {
            if let Ok(meta) = entry.metadata() {
                total = total.saturating_add(meta.len() as i64);
            }
        }
    }
    total
}
