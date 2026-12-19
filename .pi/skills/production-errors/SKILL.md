---
name: production-errors
description: Use when designing Rust errors, mapping Axum responses, or adding production diagnostics with sebs_problem, anyhow and tracing.
---

- **Branch on it?** Use a typed enum. Derive `thiserror::Error` when callers need `Display`, `Error`, sources or conversions. Map expected outcomes (missing row, conflict) before applying `anyhow` context.
- **Diagnose it?** Use `anyhow::Context` on unexpected failures. Add the operation or decision that failed, not a restatement of the driver message. Use `.with_context(|| ...)` for computed details. Preserve the source; don't stringify it.
- **Return it?** Derive `Problem` for the HTTP contract. With `anyhow`, mark one unit 5xx variant `#[problem(internal)]`. Keep variant names, literal `#[error]` titles, descriptions, `.detail()` and `.instance()` client-safe.

```rust
let user = repo.find(id).await.context("Loading account for sign-in")?
    .ok_or(UserError::NotFound)?;
```

- **Investigate it?** Keep a request span active through response conversion. Record a server-generated request ID, route, safe identifiers, latency and retry count. Correlate with `.instance()` when useful. Use `#[instrument(skip_all, fields(...))]` to allowlist fields.
- **Report once.** `tracing` emits 5xx events; with `anyhow` it includes the full chain. Audit driver errors for SQL values, tokens and personal data. If unsafe, disable automatic tracing and report sanitized fields from `problem.cause()` instead.
- **Verify** with a synthetic failure: one correlated event, useful cause, no private text in JSON or OpenAPI, and expected 4xx responses unchanged.
