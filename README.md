# sebs_problem

Return `Problem<T>` from Axum handlers to send RFC 9457 JSON and document the
same errors in Utoipa. Derive `Problem` on your error enum. No separate mapping
or serialization of the error is needed.

## Installation

```toml
[dependencies]
sebs_problem = "0.1"
thiserror = "2"
utoipa = "6"
```

```rust
use sebs_problem::Problem;

#[derive(Debug, thiserror::Error, Problem)]
pub enum UserError {
    #[error("User not found")]
    #[response(status = NOT_FOUND)]
    NotFound,

    #[error("Username already taken")]
    #[response(status = CONFLICT)]
    #[problem(type_uri = "https://example.com/problems/username-taken")]
    UsernameTaken,

    #[error("Database failed: {0}")]
    #[response(status = 500)]
    Database(String),
}

fn lookup() -> Result<(), UserError> {
    Err(UserError::NotFound)
}

async fn check() -> Result<(), Problem<UserError>> {
    lookup()?;
    Ok(())
}
```

In Cargo package `users_api`, the missing user produces HTTP 404 with
`Content-Type: application/problem+json`:

```json
{
  "type": "urn:users-api:user-error:not-found",
  "title": "User not found",
  "status": 404
}
```

- The URN is an application convention: package, enum and variant in kebab-case.
  No version or module path. Renaming any part changes the public identifier.
  Avoid same-named enums in different modules of one package. The package
  prefix is not a registered URN namespace.
- Use `#[problem(type_uri = "...")]` to keep a public identifier stable across
  renames. Supply a valid URI, preferably an absolute documentation URL.
  JSON and OpenAPI use the same value.
- **Titles are public.** An explicit `#[response(status = 500, description = "Service unavailable")]`
  wins over a literal `#[error("...")]`. Without a static message, including
  interpolated errors, the HTTP reason phrase is used. No field or Display
  output is copied. Omit thiserror entirely if you don't need it.
- Add occurrence information with `Problem::new(error).detail("Try again").instance("/requests/42")`.
  Only pass client-safe details and valid URI references.
- Use `?` for a matching `UserError`; Rust does not chain conversions from
  lower-level errors through `UserError` automatically.

## Private diagnostics with `anyhow` and `tracing`

```toml
sebs_problem = { version = "0.1", features = ["anyhow", "tracing"] }
anyhow = "1"
```

With the `anyhow` feature, mark one unit variant with a 5xx status as the
fallback for `anyhow::Error`. Handle expected outcomes separately:

```rust
# #[cfg(feature = "anyhow")]
# mod example {
use anyhow::Context;
use sebs_problem::Problem;

#[derive(Debug, Problem)]
enum UserError {
    #[response(status = NOT_FOUND)]
    NotFound,

    #[response(status = INTERNAL_SERVER_ERROR)]
    #[problem(internal)]
    Internal,
}

# type User = ();
# async fn find_user() -> anyhow::Result<Option<User>> { Ok(None) }
async fn get_user() -> Result<User, Problem<UserError>> {
    let user = find_user().await.context("Failed to load user profile")?;
    Ok(user.ok_or(UserError::NotFound)?)
}
# }
```

A missing row returns 404. A failed query returns 500 with the title
`Internal Server Error`. The context and original error stay in
`problem.cause()`, never in JSON or OpenAPI. The variant name is public
through the type URI. Use `.with_context(|| ...)` for expensive messages.

The independent `tracing` feature emits one ERROR event per 5xx response
during conversion, with status, problem type and optional instance. **With
both features enabled the event includes the full cause chain.** Check driver
messages for secrets before enabling this. For custom redaction, enable only
`anyhow` and report selected fields yourself. Configure a subscriber and
keep the request span active through response conversion in your app.

## OpenAPI

Use `#[utoipa::path(get, path = "/me")]` on a handler returning
`Result<T, Problem<UserError>>` where `T` implements `utoipa::IntoResponses`.
The default feature enables Utoipa 6's experimental `auto_into_responses`
across the dependency graph. Each mapped status appears alongside the success
response. Variants sharing a status are grouped with `anyOf`.

If automatic inference is disabled throughout the application, list
`Problem<UserError>` in the path's `responses(...)` alongside the success type.
