use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub enum Theme {
    Light,
    Dark,
    System,
}

impl Default for Theme {
    fn default() -> Self {
        Self::System
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub enum Language {
    English,
    Spanish,
    French,
    German,
    Japanese,
}

impl Language {
    pub fn label(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Spanish => "Español",
            Self::French => "Français",
            Self::German => "Deutsch",
            Self::Japanese => "日本語",
        }
    }

    pub fn prompt_name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Spanish => "Spanish",
            Self::French => "French",
            Self::German => "German",
            Self::Japanese => "Japanese",
        }
    }
}

impl Default for Language {
    fn default() -> Self {
        Self::English
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Settings {
    pub theme: Theme,
    pub language: Language,
    pub api_base_url: String,
    pub ai_model: String,
    pub knowledge_base_folder: String,
    pub soul_md_path: String,
    pub share_attachments_with_ai: bool,
    pub persist_screenshots: bool,
    pub mute_voice: bool,
}

impl Default for Settings {
    fn default() -> Self {
        let has_gemini_key = ["GEMINI_API_KEY", "GOOGLE_API_KEY"]
            .iter()
            .any(|name| std::env::var(name).ok().is_some_and(|key| !key.trim().is_empty()));
        let (api_base_url, ai_model) = if has_gemini_key {
            (
                "https://generativelanguage.googleapis.com/v1beta/openai/".into(),
                "gemini-2.5-flash".into(),
            )
        } else {
            (
                std::env::var("SENTINELPAL_BASE_URL")
                    .unwrap_or_else(|_| "http://localhost:11434/v1".into()),
                std::env::var("SENTINELPAL_FAST_MODEL")
                    .unwrap_or_else(|_| "qwen2-vl:7b".into()),
            )
        };
        Self {
            theme: Theme::System,
            language: Language::English,
            api_base_url,
            ai_model,
            knowledge_base_folder: Self::default_sentinel_dir()
                .join("kb")
                .to_string_lossy()
                .into_owned(),
            soul_md_path: Self::default_sentinel_dir()
                .join("soul.md")
                .to_string_lossy()
                .into_owned(),
            share_attachments_with_ai: false,
            persist_screenshots: false,
            mute_voice: false,
        }
    }
}

impl Settings {
    fn default_sentinel_dir() -> PathBuf {
        let base = std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("APPDATA"))
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        base.join("SentinelPal")
    }

    pub fn path() -> PathBuf {
        Self::default_sentinel_dir().join("settings.json")
    }

    pub fn load() -> Self {
        let path = Self::path();
        std::fs::read_to_string(path)
            .ok()
            .and_then(|contents| serde_json::from_str(&contents).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let knowledge_base = PathBuf::from(&self.knowledge_base_folder);
        if !knowledge_base.as_os_str().is_empty() {
            std::fs::create_dir_all(&knowledge_base).map_err(|error| error.to_string())?;
        }
        let soul_path = PathBuf::from(&self.soul_md_path);
        if let Some(parent) = soul_path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        if !soul_path.is_file() {
            std::fs::write(
                &soul_path,
                "# Soul\n\n- Be concise, calm, accurate, and practical.\n- Prefer verified facts and clearly label uncertainty.\n",
            )
            .map_err(|error| error.to_string())?;
        }
        let contents = serde_json::to_string_pretty(self).map_err(|error| error.to_string())?;
        std::fs::write(path, contents).map_err(|error| error.to_string())
    }

    pub fn prompt_context(&self) -> String {
        let mut context = String::new();

        if let Ok(soul) = std::fs::read_to_string(&self.soul_md_path) {
            if !soul.trim().is_empty() {
                context.push_str("SOUL.MD:\n");
                context.push_str(soul.trim());
                context.push_str("\n\n");
            }
        }

        let folder = PathBuf::from(&self.knowledge_base_folder);
        if folder.is_dir() {
            let mut files = Vec::new();
            collect_markdown_text_files(&folder, &mut files);
            files.sort();
            files.truncate(20);

            if !files.is_empty() {
                context.push_str("KNOWLEDGE BASE:\n");
                let mut remaining = 64 * 1024;
                for file in files {
                    let Ok(contents) = std::fs::read_to_string(&file) else {
                        continue;
                    };
                    if contents.trim().is_empty() || remaining == 0 {
                        continue;
                    }
                    let name = file
                        .strip_prefix(&folder)
                        .unwrap_or(&file)
                        .to_string_lossy();
                    context.push_str(&format!("--- {name} ---\n"));
                    let mut truncated = String::new();
                    let mut take = 0;
                    for character in contents.chars() {
                        let character_len = character.len_utf8();
                        if take + character_len > remaining {
                            break;
                        }
                        truncated.push(character);
                        take += character_len;
                    }
                    context.push_str(&truncated);
                    context.push('\n');
                    remaining = remaining.saturating_sub(take);
                }
            }
        }

        context
    }
}

fn collect_markdown_text_files(folder: &std::path::Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_markdown_text_files(&path, files);
        } else if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| matches!(extension.to_ascii_lowercase().as_str(), "md" | "markdown" | "txt"))
        {
            files.push(path);
        }
    }
}
