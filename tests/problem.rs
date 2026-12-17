use axum::{body::to_bytes, response::IntoResponse};
use sebs_problem::Problem;
use serde_json::{Value, json};
use utoipa::IntoResponses;

#[derive(Debug, thiserror::Error, Problem)]
enum UserError {
    #[error("User not found")]
    #[response(status = NOT_FOUND)]
    NotFound,
    #[error("Query failed: {0}")]
    #[response(status = 500)]
    Database(String),
    #[error("Unavailable")]
    #[response(status = INTERNAL_SERVER_ERROR, description = "Try later")]
    Down {},
}

#[tokio::test]
async fn wire_and_schema_agree() {
    let docs = serde_json::to_value(Problem::<UserError>::responses()).unwrap();
    let response = Problem::new(UserError::NotFound)
        .detail("Unknown id")
        .instance("/requests/1")
        .into_response();
    assert_eq!(response.status(), 404);
    assert_eq!(
        response.headers()["content-type"],
        "application/problem+json"
    );
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 1024).await.unwrap()).unwrap();
    assert_eq!(
        body,
        json!({"type":"urn:sebs-problem:user-error:not-found","title":"User not found","status":404,"detail":"Unknown id","instance":"/requests/1"})
    );
    let props = &docs["404"]["content"]["application/problem+json"]["schema"]["properties"];
    for field in ["type", "title", "status"] {
        assert_eq!(props[field]["enum"][0], body[field]);
    }
    let alternatives = &docs["500"]["content"]["application/problem+json"]["schema"]["anyOf"];
    assert_eq!(alternatives.as_array().unwrap().len(), 2);
    for (error, title) in [
        (
            UserError::Database("private".into()),
            "Internal Server Error",
        ),
        (UserError::Down {}, "Try later"),
    ] {
        let response = Problem::from(error).into_response();
        assert_eq!(response.status(), 500);
        let bytes = to_bytes(response.into_body(), 1024).await.unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["title"], title);
        assert_eq!(body.as_object().unwrap().len(), 3);
        assert!(!body.to_string().contains("private"));
    }
}
