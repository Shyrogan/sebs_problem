#![cfg(feature = "anyhow")]

use anyhow::Context;
use axum::{body::to_bytes, response::IntoResponse};
use sebs_problem::Problem;
use serde_json::{Value, json};
use utoipa::IntoResponses;

#[derive(Debug, Problem)]
enum LookupError {
    #[response(status = NOT_FOUND)]
    NotFound,
    #[response(status = 500)]
    #[problem(internal)]
    Internal,
}

fn lookup() -> Result<(), Problem<LookupError>> {
    Err(std::io::Error::other("private driver error")).with_context(|| "private query context")?;
    Ok(())
}

#[tokio::test]
async fn context_survives_conversion_but_stays_private() {
    let problem = lookup().unwrap_err();
    assert!(matches!(problem.error(), LookupError::Internal));
    let cause = problem.cause().unwrap();
    assert_eq!(cause.to_string(), "private query context");
    assert!(cause.downcast_ref::<std::io::Error>().is_some());
    let response = problem.into_response();
    assert_eq!(response.status(), 500);
    let bytes = to_bytes(response.into_body(), 1024).await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes).unwrap(),
        json!({
            "type": "urn:sebs-problem:lookup-error:internal",
            "title": "Internal Server Error",
            "status": 500
        })
    );
    let docs = serde_json::to_string(&Problem::<LookupError>::responses()).unwrap();
    assert!(!docs.contains("private"));
    assert!(!docs.contains("cause"));
    let missing = Problem::from(LookupError::NotFound);
    assert!(missing.cause().is_none());
    assert_eq!(missing.into_response().status(), 404);
}

#[cfg(feature = "tracing")]
#[test]
fn reports_the_chain_once_and_skips_client_errors() {
    use std::sync::{Arc, Mutex};
    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().write(bytes)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let output = Buffer::default();
    let writer = output.clone();
    let subscriber = tracing_subscriber::fmt()
        .without_time()
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        let _ = Problem::from(LookupError::NotFound).into_response();
        let _ = lookup()
            .unwrap_err()
            .instance("/requests/42")
            .into_response();
    });
    let log = String::from_utf8(output.0.lock().unwrap().clone()).unwrap();
    assert_eq!(log.matches("Request failed").count(), 1);
    assert!(log.contains("private query context: private driver error"));
    assert!(log.contains("/requests/42"));
}
