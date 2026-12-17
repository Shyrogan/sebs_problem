# sebs_problem

Return `Problem<T>` from Axum handlers to send RFC 9457 JSON and document the
same errors in Utoipa. Derive `Problem` on your error enum. No separate mapping
or serialization of the error is needed.

From a sibling application:

```toml
[dependencies]
sebs_problem = { path = "../sebs_problem" }
sebs_utoipa_axum = { path = "../sebs_utoipa_axum" } # optional success responses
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
- **Titles are public.** An explicit `#[response(status = 500, description = "Service unavailable")]`
  wins over a literal `#[error("...")]`. Without a static message, including
  interpolated errors, the HTTP reason phrase is used. No field or Display
  output is copied. Omit thiserror entirely if you don't need it.
- Add occurrence information with `Problem::new(error).detail("Try again").instance("/requests/42")`.
  Only pass client-safe details and valid URI references.
- Use `?` for a matching `UserError`; Rust does not chain conversions from
  lower-level errors through `UserError` automatically.

## OpenAPI

Use `#[utoipa::path(get, path = "/me")]` on a handler returning
`Result<sebs_utoipa_axum::response::Json<User>, Problem<UserError>>`.
The default feature enables Utoipa 6's experimental `auto_into_responses`
across the dependency graph. Each mapped status appears alongside the success
response. Variants sharing a status are grouped with `anyOf`.

If automatic inference is disabled throughout the application, list
`Problem<UserError>` in the path's `responses(...)` alongside the success type.
