use serde::{Deserialize, Serialize};
use std::cell::Cell;

mod catalogue {
    include!("language_strings.rs");
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    Fr,
    En,
    Es,
    It,
    De,
}

impl Language {
    pub const ALL: [Self; 5] = [Self::Fr, Self::En, Self::Es, Self::It, Self::De];

    pub fn name(self) -> &'static str {
        match self {
            Self::Fr => "Français",
            Self::En => "English",
            Self::Es => "Español",
            Self::It => "Italiano",
            Self::De => "Deutsch",
        }
    }

    pub fn flag(self) -> &'static [u8] {
        match self {
            Self::Fr => include_bytes!("../assets/flags/fr.png"),
            Self::En => include_bytes!("../assets/flags/en.png"),
            Self::Es => include_bytes!("../assets/flags/es.png"),
            Self::It => include_bytes!("../assets/flags/it.png"),
            Self::De => include_bytes!("../assets/flags/de.png"),
        }
    }

    fn translate(self, french: &str) -> &str {
        let column = match self {
            Self::Fr => return french,
            Self::En => 0,
            Self::Es => 1,
            Self::It => 2,
            Self::De => 3,
        };
        let strings = catalogue::STRINGS;
        strings
            .binary_search_by_key(&french, |(key, _)| *key)
            .map_or(french, |index| strings[index].1[column])
    }
}

thread_local! {
    static CURRENT: Cell<Language> = const { Cell::new(Language::Fr) };
}

pub fn activate(language: Language) {
    CURRENT.set(language);
}

pub fn tr(french: &str) -> &str {
    CURRENT.get().translate(french)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_settings_keep_french_and_preferences_round_trip() {
        let mut config: crate::config::Config = serde_json::from_str("{}").unwrap();
        assert_eq!(config.language, Language::Fr);
        for language in Language::ALL {
            config.language = language;
            let json = serde_json::to_string(&config).unwrap();
            let loaded: crate::config::Config = serde_json::from_str(&json).unwrap();
            assert_eq!(loaded.language, language);
            assert!(image::load_from_memory(language.flag()).is_ok());
        }
    }

    #[test]
    fn catalogue_is_sorted_and_has_all_language_choices() {
        assert!(catalogue::STRINGS
            .windows(2)
            .all(|pair| pair[0].0 < pair[1].0));
        for (language, label) in Language::ALL
            .into_iter()
            .zip(["Langue", "Language", "Idioma", "Lingua", "Sprache"])
        {
            assert_eq!(language.translate("Langue"), label);
            assert_eq!(language.translate("MandaLens"), "MandaLens");
        }
    }
}
