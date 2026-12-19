#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

/// Derive [`ProblemType`] for an enum. Each variant needs a 4xx or 5xx status.
///
/// ```compile_fail
/// #[derive(sebs_problem::Problem)]
/// enum MissingStatus { NotFound }
/// ```
///
/// ```compile_fail
/// #[derive(sebs_problem::Problem)]
/// enum InvalidStatus { #[response(status = 200)] Ok }
/// const _: &[sebs_problem::Definition] =
///     <InvalidStatus as sebs_problem::ProblemType>::DEFINITIONS;
/// ```
///
/// Problem type identifiers must be unique within the enum.
///
/// ```compile_fail
/// #[derive(sebs_problem::Problem)]
/// enum Duplicate {
///     #[response(status = 404)]
///     #[problem(type_uri = "urn:example:missing")]
///     First,
///     #[response(status = 410)]
///     #[problem(type_uri = "urn:example:missing")]
///     Second,
/// }
/// ```
pub use sebs_problem_derive::Problem;

use std::collections::BTreeMap;

pub use axum::http::StatusCode;
use axum::{
    Json,
    http::header::CONTENT_TYPE,
    response::{IntoResponse, Response},
};
use serde::Serialize;
use utoipa::{
    IntoResponses, PartialSchema,
    openapi::{
        ContentBuilder, RefOr,
        response::{Response as ApiResponse, ResponseBuilder},
        schema::{AnyOfBuilder, ObjectBuilder, Type},
    },
};

const MEDIA_TYPE: &str = "application/problem+json";

/// Public metadata shared by the wire representation and the OpenAPI response.
#[derive(Clone, Copy, Debug)]
pub struct Definition {
    pub status: StatusCode,
    pub type_uri: &'static str,
    pub title: Option<&'static str>,
}

impl Definition {
    fn title(self) -> &'static str {
        self.title
            .or_else(|| self.status.canonical_reason())
            .unwrap_or("Error")
    }

    fn schema(self) -> ObjectBuilder {
        let literal = |value: &'static str| {
            ObjectBuilder::new()
                .schema_type(Type::String)
                .enum_values(Some([value]))
        };
        ObjectBuilder::new()
            .property("type", literal(self.type_uri))
            .required("type")
            .property("title", literal(self.title()))
            .required("title")
            .property(
                "status",
                ObjectBuilder::new()
                    .schema_type(Type::Integer)
                    .enum_values(Some([self.status.as_u16()])),
            )
            .required("status")
            .property("detail", String::schema())
            .property("instance", String::schema())
    }
}

/// Maps each error to one of the definitions advertised in OpenAPI.
pub trait ProblemType {
    const DEFINITIONS: &'static [Definition];
    fn definition(&self) -> Definition;
}

/// The fallback server error selected by `#[problem(internal)]` (requires `anyhow`).
#[cfg(feature = "anyhow")]
pub trait InternalProblem: ProblemType {
    fn internal() -> Self;
}

/// An application error with optional, explicitly public occurrence information.
#[derive(Debug)]
#[must_use]
pub struct Problem<T> {
    error: T,
    #[cfg(feature = "anyhow")]
    cause: Option<anyhow::Error>,
    detail: Option<String>,
    instance: Option<String>,
}

impl<T> Problem<T> {
    pub fn new(error: T) -> Self {
        Self {
            error,
            #[cfg(feature = "anyhow")]
            cause: None,
            detail: None,
            instance: None,
        }
    }

    /// Set a client-safe explanation. Never pass private diagnostics here.
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// URI reference identifying this occurrence.
    pub fn instance(mut self, uri: impl Into<String>) -> Self {
        self.instance = Some(uri.into());
        self
    }

    /// Private diagnostic chain retained by the `anyhow` conversion.
    #[cfg(feature = "anyhow")]
    pub fn cause(&self) -> Option<&anyhow::Error> {
        self.cause.as_ref()
    }

    pub fn error(&self) -> &T {
        &self.error
    }
}

impl<T> From<T> for Problem<T> {
    fn from(error: T) -> Self {
        Self::new(error)
    }
}

#[cfg(feature = "anyhow")]
impl<T: InternalProblem> From<anyhow::Error> for Problem<T> {
    fn from(cause: anyhow::Error) -> Self {
        Self {
            cause: Some(cause),
            ..Self::new(T::internal())
        }
    }
}

#[derive(Serialize)]
struct Body {
    r#type: &'static str,
    title: &'static str,
    status: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    instance: Option<String>,
}

impl<T: ProblemType> IntoResponse for Problem<T> {
    fn into_response(self) -> Response {
        let def = self.error.definition();
        #[cfg(feature = "tracing")]
        if def.status.is_server_error() {
            #[cfg(feature = "anyhow")]
            let cause = || self.cause().map(|err| format!("{err:#}"));
            #[cfg(not(feature = "anyhow"))]
            let cause = || tracing::field::Empty;
            tracing::error!(
                status = def.status.as_u16(),
                problem_type = def.type_uri,
                instance = self.instance.as_deref(),
                error = cause(),
                "Request failed"
            );
        }
        let body = Body {
            r#type: def.type_uri,
            title: def.title(),
            status: def.status.as_u16(),
            detail: self.detail,
            instance: self.instance,
        };
        (def.status, [(CONTENT_TYPE, MEDIA_TYPE)], Json(body)).into_response()
    }
}

impl<T: ProblemType> IntoResponses for Problem<T> {
    fn responses() -> BTreeMap<String, RefOr<ApiResponse>> {
        let mut groups = BTreeMap::new();
        for def in T::DEFINITIONS {
            groups.entry(def.status).or_insert_with(Vec::new).push(*def);
        }
        groups
            .into_iter()
            .map(|(status, defs)| {
                let (description, schema) = match defs.as_slice() {
                    [def] => (
                        def.title(),
                        utoipa::openapi::Schema::Object(def.schema().build()),
                    ),
                    _ => {
                        let alternatives = defs.iter().fold(AnyOfBuilder::new(), |builder, def| {
                            builder.item(def.schema())
                        });
                        (
                            status.canonical_reason().unwrap_or("Error"),
                            utoipa::openapi::Schema::AnyOf(alternatives.build()),
                        )
                    }
                };
                let response = ResponseBuilder::new()
                    .description(description)
                    .content(MEDIA_TYPE, ContentBuilder::new().schema(Some(schema)))
                    .build();
                (status.as_str().to_owned(), response.into())
            })
            .collect()
    }
}
