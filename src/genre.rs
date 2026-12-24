use serde::Deserialize;

use crate::wire::non_blank;

/// A genre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Genre {
    /// The service's genre id, for example `rusrap`.
    pub id: String,
    /// The title, in Russian.
    pub title: String,
}

/// One entry of a `genres` response.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WireGenre {
    id: Option<String>,
    title: Option<String>,
    sub_genres: Vec<Self>,
}

/// Flatten the tree, parents before children. An entry without an id or a title is
/// skipped, but its children are kept.
pub(crate) fn flatten(genres: &[WireGenre]) -> Vec<Genre> {
    let mut flattened = Vec::new();
    push_flattened(genres, &mut flattened);
    flattened
}

fn push_flattened(genres: &[WireGenre], flattened: &mut Vec<Genre>) {
    for genre in genres {
        if let Some((id, title)) =
            non_blank(genre.id.as_deref()).zip(non_blank(genre.title.as_deref()))
        {
            flattened.push(Genre { id, title });
        }

        push_flattened(&genre.sub_genres, flattened);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Envelope;

    fn wire(id: Option<&str>, title: Option<&str>, sub_genres: Vec<WireGenre>) -> WireGenre {
        WireGenre {
            id: id.map(ToString::to_string),
            title: title.map(ToString::to_string),
            sub_genres,
        }
    }

    #[test]
    fn a_root_and_its_sub_genres_are_all_answered() {
        let flattened = flatten(&[wire(
            Some("rap"),
            Some("Рэп и хип-хоп"),
            vec![
                wire(Some("rusrap"), Some("Русский рэп"), Vec::new()),
                wire(Some("foreignrap"), Some("Зарубежный рэп"), Vec::new()),
            ],
        )]);

        assert_eq!(
            flattened,
            vec![
                Genre {
                    id: "rap".to_string(),
                    title: "Рэп и хип-хоп".to_string(),
                },
                Genre {
                    id: "rusrap".to_string(),
                    title: "Русский рэп".to_string(),
                },
                Genre {
                    id: "foreignrap".to_string(),
                    title: "Зарубежный рэп".to_string(),
                },
            ]
        );
    }

    #[test]
    fn an_entry_with_no_title_is_skipped_and_its_siblings_kept() {
        let flattened = flatten(&[
            wire(
                Some("untitled"),
                None,
                vec![wire(Some("child"), Some("Ребёнок"), Vec::new())],
            ),
            wire(None, Some("Без идентификатора"), Vec::new()),
            wire(Some("blank"), Some("   "), Vec::new()),
            wire(Some("pop"), Some("Поп"), Vec::new()),
        ]);

        assert_eq!(
            flattened.iter().map(|entry| &entry.id).collect::<Vec<_>>(),
            vec!["child", "pop"]
        );
    }

    #[test]
    fn the_captured_genres_are_flattened_and_unreadable_ones_skipped() {
        let genres: Vec<WireGenre> =
            serde_json::from_str::<Envelope<_>>(include_str!("../fixtures/genres.json"))
                .expect("the fixture is readable")
                .into_result("the genres")
                .expect("no error in the envelope");
        let ids: Vec<String> = flatten(&genres).into_iter().map(|genre| genre.id).collect();

        assert_eq!(
            ids,
            [
                "all",
                "rap",
                "rusrap",
                "foreignrap",
                "trap",
                "electronics",
                "pop"
            ]
        );
    }
}
