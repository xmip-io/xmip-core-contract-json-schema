//! The releases of JSON Schema a schema may be written in, and the
//! meta-schema of each, which says what a schema of it is. The meta-schemas
//! are built in (`metaschema/`), so a schema is held to its own and none is
//! fetched (ADR-0045).

use crate::schema::Schema;
use serde_json::Value;
use std::sync::LazyLock;

/// A release of JSON Schema, oldest first.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Dialect {
    Draft4,
    Draft6,
    Draft7,
    Draft2019,
    /// The newest, and what a schema naming no `$schema` is read as.
    Draft2020,
}

impl Dialect {
    /// Every release read, oldest first.
    pub const ALL: [Self; 5] = [
        Self::Draft4,
        Self::Draft6,
        Self::Draft7,
        Self::Draft2019,
        Self::Draft2020,
    ];

    /// The release whose meta-schema is at `uri`, a `$schema`'s word.
    #[must_use]
    pub fn at(uri: &str) -> Option<Self> {
        let uri = uri.trim_end_matches('#');
        Self::ALL.into_iter().find(|dialect| dialect.uri() == uri)
    }

    /// Where its meta-schema is said to be.
    #[must_use]
    pub const fn uri(self) -> &'static str {
        match self {
            Self::Draft4 => "http://json-schema.org/draft-04/schema",
            Self::Draft6 => "http://json-schema.org/draft-06/schema",
            Self::Draft7 => "http://json-schema.org/draft-07/schema",
            Self::Draft2019 => "https://json-schema.org/draft/2019-09/schema",
            Self::Draft2020 => "https://json-schema.org/draft/2020-12/schema",
        }
    }

    /// The keyword that names a schema: `id` until draft 6.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Draft4 => "id",
            _ => "$id",
        }
    }

    /// Whether a `$ref` hides every keyword beside it, as it did until
    /// 2019-09.
    #[must_use]
    pub fn hides_beside_a_reference(self) -> bool {
        self <= Self::Draft7
    }

    /// Its meta-schema, compiled once.
    pub(crate) fn metaschema(self) -> &'static Schema {
        static ALL: LazyLock<Vec<Schema>> = LazyLock::new(|| {
            Dialect::ALL
                .into_iter()
                .filter_map(|dialect| document(dialect.uri()))
                .filter_map(|metaschema| Schema::unchecked(metaschema, &[]).ok())
                .collect()
        });
        // Every one is there and compiles, which a test holds.
        &ALL[self as usize]
    }
}

/// The meta-schema documents, each by the address it is known by.
static DOCUMENTS: LazyLock<Vec<(String, Value)>> = LazyLock::new(|| {
    [
        include_str!("metaschema/draft-04.json"),
        include_str!("metaschema/draft-06.json"),
        include_str!("metaschema/draft-07.json"),
        include_str!("metaschema/2019-09/schema.json"),
        include_str!("metaschema/2019-09/core.json"),
        include_str!("metaschema/2019-09/applicator.json"),
        include_str!("metaschema/2019-09/validation.json"),
        include_str!("metaschema/2019-09/meta-data.json"),
        include_str!("metaschema/2019-09/format.json"),
        include_str!("metaschema/2019-09/content.json"),
        include_str!("metaschema/2020-12/schema.json"),
        include_str!("metaschema/2020-12/core.json"),
        include_str!("metaschema/2020-12/applicator.json"),
        include_str!("metaschema/2020-12/unevaluated.json"),
        include_str!("metaschema/2020-12/validation.json"),
        include_str!("metaschema/2020-12/meta-data.json"),
        include_str!("metaschema/2020-12/format-annotation.json"),
        include_str!("metaschema/2020-12/format-assertion.json"),
        include_str!("metaschema/2020-12/content.json"),
    ]
    .into_iter()
    .filter_map(|text| serde_json::from_str::<Value>(text).ok())
    .filter_map(|document| {
        let id = document.get("$id").or_else(|| document.get("id"))?;
        let uri = id.as_str()?.trim_end_matches('#').to_string();
        Some((uri, document))
    })
    .collect()
});

/// The built-in document at `uri`, when it is one.
pub(crate) fn document(uri: &str) -> Option<&'static Value> {
    DOCUMENTS
        .iter()
        .find(|(at, _)| at == uri)
        .map(|(_, document)| document)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_dialect_has_its_metaschema_and_each_holds_to_itself() {
        assert_eq!(DOCUMENTS.len(), 19, "a built-in document is no JSON");
        for dialect in Dialect::ALL {
            let metaschema = document(dialect.uri()).expect("it should be built in");
            let issues = dialect
                .metaschema()
                .check(metaschema, metaschema.to_string().len());
            assert!(issues.is_empty(), "{dialect:?}: {issues:?}");
            assert_eq!(Dialect::at(&format!("{}#", dialect.uri())), Some(dialect));
        }
        assert_eq!(Dialect::at("https://example.test/schema"), None);
    }
}
