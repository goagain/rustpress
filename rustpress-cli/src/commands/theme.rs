use anyhow::{Context, Result};
use clap::{Args, Subcommand};
use colored::*;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use zip::{ZipWriter, write::SimpleFileOptions};

/// Theme-related commands
#[derive(Args)]
pub struct ThemeArgs {
    #[command(subcommand)]
    pub command: ThemeCommand,
}

#[derive(Subcommand)]
pub enum ThemeCommand {
    /// Pack a theme directory into a file that can be uploaded or published
    Pack {
        /// Directory that contains theme.toml
        #[arg(default_value = ".")]
        directory: PathBuf,

        /// Directory for the package
        #[arg(long, default_value = ".")]
        output_dir: PathBuf,
    },
}

pub fn handle_theme_command(args: &ThemeArgs) -> Result<()> {
    match &args.command {
        ThemeCommand::Pack {
            directory,
            output_dir,
        } => {
            let path = pack(directory, output_dir)?;
            println!("{} {}", "✅ Theme packed:".green().bold(), path.display());
            Ok(())
        }
    }
}

fn pack(directory: &Path, output_dir: &Path) -> Result<PathBuf> {
    let manifest = fs::read_to_string(directory.join("theme.toml"))
        .with_context(|| format!("{} has no theme.toml", directory.display()))?;
    let manifest: toml::Table = toml::from_str(&manifest)?;
    let field = |name: &str| {
        manifest
            .get(name)
            .and_then(|v| v.as_str())
            .with_context(|| format!("theme.toml has no {name:?}"))
    };
    let (id, version) = (field("id")?, field("version")?);
    field("api")?;
    anyhow::ensure!(
        directory.join("templates/index.html").is_file(),
        "templates/index.html is missing"
    );

    // Only what themes consist of, so that nothing is published by accident
    let mut files = vec![PathBuf::from("theme.toml")];
    for folder in ["templates", "assets"] {
        collect(directory, Path::new(folder), &mut files)?;
    }
    files.sort();

    fs::create_dir_all(output_dir)?;
    let output = output_dir.join(format!("{id}-{version}.zip"));
    let mut zip = ZipWriter::new(fs::File::create(&output)?);
    for file in files {
        let name = file.to_string_lossy().replace('\\', "/");
        // With a fixed time, the same theme always gives the same file
        let options = SimpleFileOptions::default().last_modified_time(zip::DateTime::default());
        zip.start_file(name, options)?;
        zip.write_all(&fs::read(directory.join(&file))?)?;
    }
    zip.finish()?;
    Ok(output)
}

fn collect(root: &Path, folder: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    if !root.join(folder).is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(root.join(folder))? {
        let entry = entry?;
        let path = folder.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            collect(root, &path, files)?;
        } else if kind.is_file() && !entry.file_name().to_string_lossy().starts_with('.') {
            files.push(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_only_theme_files() {
        let theme = tempfile::tempdir().unwrap();
        let write = |name: &str, content: &str| {
            let path = theme.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        };
        write(
            "theme.toml",
            "id = \"a\"\nversion = \"1.2.0\"\napi = \"1.0\"\n",
        );
        write("secret.txt", "x");
        write("assets/fonts/a.woff2", "x");
        write("assets/.DS_Store", "x");
        assert!(pack(theme.path(), theme.path()).is_err());

        write("templates/index.html", "x");
        let output = pack(theme.path(), theme.path()).unwrap();
        assert_eq!(output.file_name().unwrap(), "a-1.2.0.zip");
        let archive = zip::ZipArchive::new(fs::File::open(output).unwrap()).unwrap();
        let mut names: Vec<_> = archive.file_names().map(|name| name.unwrap()).collect();
        names.sort();
        assert_eq!(
            names,
            ["assets/fonts/a.woff2", "templates/index.html", "theme.toml"]
        );
    }
}
