use anyhow::{Context, Result};
use rust_embed::RustEmbed;

// A copy of /wit, because a published crate cannot contain files from outside
// its own directory. A test checks that both are the same.
#[derive(RustEmbed)]
#[folder = "wit/"]
struct WitAssets;

/// Name and content of every WIT file of the plugin API
pub fn files() -> Result<Vec<(String, String)>> {
    WitAssets::iter()
        .map(|name| {
            let asset = WitAssets::get(&name)
                .with_context(|| format!("Failed to get embedded asset: {name}"))?;
            let content = String::from_utf8(asset.data.into_owned())
                .with_context(|| format!("Failed to decode UTF-8 content for: {name}"))?;
            Ok((name.into_owned(), content))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::Path;

    fn lines(s: &str) -> Vec<String> {
        s.lines().map(String::from).collect()
    }

    #[test]
    fn the_copy_matches_the_plugin_api() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../wit");
        let expected: BTreeMap<String, Vec<String>> = fs::read_dir(source)
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (
                    entry.file_name().into_string().unwrap(),
                    lines(&fs::read_to_string(entry.path()).unwrap()),
                )
            })
            .collect();
        let copy: BTreeMap<String, Vec<String>> = super::files()
            .unwrap()
            .into_iter()
            .map(|(name, content)| (name, lines(&content)))
            .collect();
        assert!(
            copy == expected,
            "rustpress-cli/wit differs from wit. Replace it with a copy of wit"
        );
    }
}
