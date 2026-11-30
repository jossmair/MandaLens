use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Bar {
    Top,
    Left,
    Frozen,
    Annotation,
}

impl Bar {
    pub const ALL: [Self; 4] = [Self::Top, Self::Left, Self::Frozen, Self::Annotation];

    pub fn label(self) -> &'static str {
        match self {
            Self::Top => "Barre du haut",
            Self::Left => "Outils à gauche",
            Self::Frozen => "Image figée",
            Self::Annotation => "Annotation",
        }
    }
}

#[derive(PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    pub id: String,
    pub bar: Bar,
    pub visible: bool,
}

#[derive(Clone, Copy)]
pub struct Button<A> {
    pub id: &'static str,
    pub label: &'static str,
    pub home: Bar,
    pub visible_by_default: bool,
    pub action: A,
}

pub fn defaults<A>(catalogue: &[Button<A>]) -> Vec<Placement> {
    catalogue
        .iter()
        .map(|button| Placement {
            id: button.id.into(),
            bar: button.home,
            visible: button.visible_by_default,
        })
        .collect()
}

pub fn reconcile<A>(placements: &mut Vec<Placement>, catalogue: &[Button<A>]) {
    let mut seen = std::collections::HashSet::new();
    placements.retain(|entry| {
        catalogue.iter().any(|button| button.id == entry.id) && seen.insert(entry.id.clone())
    });
    placements.extend(
        defaults(catalogue)
            .into_iter()
            .filter(|entry| seen.insert(entry.id.clone())),
    );
}

pub fn accepts(bar: Bar, id: &str) -> bool {
    !matches!(id, "freeze" | "annotate") || matches!(bar, Bar::Top | Bar::Left)
}

pub fn move_button(placements: &mut Vec<Placement>, id: &str, bar: Bar, before: Option<&str>) {
    if !accepts(bar, id) || before == Some(id) {
        return;
    }
    let Some(from) = placements.iter().position(|entry| entry.id == id) else {
        return;
    };
    let mut entry = placements.remove(from);
    entry.bar = bar;
    let to = match before {
        Some(next) => placements
            .iter()
            .position(|entry| entry.bar == bar && entry.id == next),
        None => placements
            .iter()
            .rposition(|entry| entry.bar == bar)
            .map(|i| i + 1),
    };
    placements.insert(to.unwrap_or(placements.len()), entry);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_layout_retains_order_visibility_and_destination() {
        let catalogue = [
            Button {
                id: "photo",
                label: "Photo",
                home: Bar::Top,
                visible_by_default: true,
                action: (),
            },
            Button {
                id: "phone",
                label: "Téléphone",
                home: Bar::Top,
                visible_by_default: true,
                action: (),
            },
            Button {
                id: "zoom",
                label: "Agrandir",
                home: Bar::Frozen,
                visible_by_default: true,
                action: (),
            },
        ];
        let state = r#"[
            {"id":"phone","bar":"left","visible":true},
            {"id":"photo","bar":"left","visible":false},
            {"id":"removed","bar":"left","visible":true},
            {"id":"photo","bar":"annotation","visible":true}
        ]"#;
        let mut placements: Vec<Placement> = serde_json::from_str(state).unwrap();
        reconcile(&mut placements, &catalogue);
        assert_eq!(placements.len(), 3);
        assert_eq!(placements[0].id, "phone");
        assert_eq!(placements[1].bar, Bar::Left);
        assert!(!placements[1].visible);
        assert_eq!(placements[2].bar, Bar::Frozen);
        assert_eq!(
            serde_json::to_string(&placements).unwrap(),
            r#"[{"id":"phone","bar":"left","visible":true},{"id":"photo","bar":"left","visible":false},{"id":"zoom","bar":"frozen","visible":true}]"#
        );
    }

    #[test]
    fn dropping_changes_the_target_order_and_keeps_visibility() {
        let mut placements: Vec<Placement> = serde_json::from_str(
            r#"[
            {"id":"freeze","bar":"top","visible":true},
            {"id":"photo","bar":"top","visible":true},
            {"id":"phone","bar":"left","visible":false},
            {"id":"paper","bar":"frozen","visible":true}
        ]"#,
        )
        .unwrap();
        move_button(&mut placements, "phone", Bar::Top, Some("freeze"));
        assert_eq!(placements[0].id, "phone");
        assert_eq!(placements[0].bar, Bar::Top);
        assert!(!placements[0].visible);
        move_button(&mut placements, "phone", Bar::Top, None);
        assert_eq!(placements[2].id, "phone");
        move_button(&mut placements, "freeze", Bar::Frozen, Some("paper"));
        assert_eq!(placements[0].bar, Bar::Top);
        move_button(&mut placements, "photo", Bar::Annotation, None);
        assert_eq!(placements.last().unwrap().bar, Bar::Annotation);
    }
}
