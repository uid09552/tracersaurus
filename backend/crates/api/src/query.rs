//! List query parameters: `limit`, `cursor`, `sort` and named filters, parsed
//! against what the endpoint documents. Anything else is a 400 that names the
//! parameter, so a typo never silently returns unfiltered data.

use axum::{extract::Query, http::Uri};

use crate::{
    pagination::{Cursor, MAX_CURSOR_LEN},
    problem::{ApiError, FieldError},
};

const DEFAULT_LIMIT: u32 = 50;
const MAX_LIMIT: u32 = 200;

/// What a list endpoint accepts. Declared once per endpoint, as a constant.
#[derive(Debug, Clone, Copy)]
pub struct QuerySpec {
    /// Sortable fields, without direction (`createdAt`).
    pub sorts: &'static [&'static str],
    /// Default sort, optionally with a leading `-` for descending.
    pub default_sort: &'static str,
    /// Filter parameters: name, and whether it may be repeated (values are ANDed).
    pub filters: &'static [(&'static str, bool)],
}

/// A validated sort.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sort {
    pub field: &'static str,
    pub descending: bool,
}

/// A validated list query.
#[derive(Debug, Clone)]
pub struct ListQuery {
    pub limit: u32,
    pub cursor: Option<Cursor>,
    pub sort: Sort,
    filters: Vec<(String, String)>,
}

impl ListQuery {
    /// Every value of a (repeatable) filter, in request order.
    pub fn filter_values(&self, name: &str) -> Vec<&str> {
        self.filters
            .iter()
            .filter(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
            .collect()
    }

    pub fn filter_value(&self, name: &str) -> Option<&str> {
        self.filter_values(name).into_iter().next()
    }
}

impl QuerySpec {
    fn sort_options(&self) -> Vec<String> {
        self.sorts
            .iter()
            .flat_map(|field| [(*field).to_owned(), format!("-{field}")])
            .collect()
    }

    fn parse_sort(&self, text: &str) -> Option<Sort> {
        let (descending, name) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        self.sorts
            .iter()
            .find(|field| **field == name)
            .map(|field| Sort { field, descending })
    }

    /// Parses the query string of `uri`. Reports every problem at once.
    pub fn parse(&self, uri: &Uri) -> Result<ListQuery, ApiError> {
        self.parse_with_page_size(uri, DEFAULT_LIMIT, MAX_LIMIT)
    }

    /// As [`Self::parse`], for an endpoint with smaller pages.
    pub fn parse_with_page_size(
        &self,
        uri: &Uri,
        default_limit: u32,
        max_limit: u32,
    ) -> Result<ListQuery, ApiError> {
        let Query(pairs) = Query::<Vec<(String, String)>>::try_from_uri(uri)
            .map_err(|_| ApiError::bad_request("the query string cannot be decoded"))?;

        let mut errors = Vec::new();
        let mut allowed = Vec::new();
        let mut limit = None;
        let mut cursor_text = None;
        let mut sort_text = None;
        let mut filters: Vec<(String, String)> = Vec::new();

        for (key, value) in pairs {
            let slot = |taken: bool, errors: &mut Vec<FieldError>| {
                if taken {
                    errors.push(FieldError::new(
                        format!("#/query/{key}"),
                        "given more than once",
                    ));
                }
                taken
            };
            match key.as_str() {
                "limit" if !slot(limit.is_some(), &mut errors) => limit = Some(value),
                "cursor" if !slot(cursor_text.is_some(), &mut errors) => cursor_text = Some(value),
                "sort" if !slot(sort_text.is_some(), &mut errors) => sort_text = Some(value),
                "limit" | "cursor" | "sort" => {}
                other => match self.filters.iter().find(|(name, _)| *name == other) {
                    Some((_, repeatable)) => {
                        if !repeatable && filters.iter().any(|(name, _)| name == other) {
                            errors.push(FieldError::new(
                                format!("#/query/{other}"),
                                "given more than once",
                            ));
                        } else {
                            filters.push((key, value));
                        }
                    }
                    None => errors.push(FieldError::new(
                        format!("#/query/{other}"),
                        "unknown parameter",
                    )),
                },
            }
        }

        let limit = match limit {
            None => default_limit,
            Some(text) => match text.parse::<u32>() {
                Ok(n) if (1..=max_limit).contains(&n) => n,
                _ => {
                    errors.push(FieldError::new(
                        "#/query/limit",
                        format!("must be a whole number from 1 to {max_limit}"),
                    ));
                    default_limit
                }
            },
        };

        let cursor = match cursor_text {
            None => None,
            Some(text) if text.len() <= MAX_CURSOR_LEN => match Cursor::decode(&text) {
                Some(cursor) => Some(cursor),
                None => {
                    errors.push(FieldError::new("#/query/cursor", "not a valid cursor"));
                    None
                }
            },
            Some(_) => {
                errors.push(FieldError::new("#/query/cursor", "not a valid cursor"));
                None
            }
        };

        let sort = match sort_text {
            None => self.parse_sort(self.default_sort),
            Some(text) => {
                let parsed = self.parse_sort(&text);
                if parsed.is_none() {
                    errors.push(FieldError::new("#/query/sort", "not a sortable field"));
                    allowed = self.sort_options();
                }
                parsed
            }
        };

        match (errors.is_empty(), sort) {
            (true, Some(sort)) => Ok(ListQuery {
                limit,
                cursor,
                sort,
                filters,
            }),
            (true, None) => Err(ApiError::internal()),
            (false, _) => Err(ApiError::validation(errors).with_allowed(allowed)),
        }
    }
}
