//! Publishing commands over the authenticated App API.
use super::{
    setup::{envelope, not_found},
    subsessions::decode_component,
    *,
};
use crate::gateway::{AppLibraryCommand as C, PublishSource, PublishingRequest as P};
use serde_json::{Value, json};

pub(super) async fn item(
    state: &HttpState,
    request: Request<Body>,
    id: &str,
) -> Result<Response, HttpError> {
    let setup = state.application.setup()?;
    let status = setup.publishing(P::Status).await?;
    if status["signed_in"] == false {
        return Err(HttpError::public(
            401,
            "butler_account_signed_out",
            "Sign in to your Butler account first.",
        ));
    }

    let id = id.to_owned();
    let item = state
        .application
        .library(C::Item { id: id.clone() })
        .await?;
    let data = match request.method().clone() {
        Method::GET if item["kind"] == "doc" => json!({"signed_in": true}),
        Method::GET => {
            setup
                .publishing(P::Preview {
                    source: source(&item)?,
                })
                .await?
        }
        method @ (Method::POST | Method::PUT) => {
            let body = share_body(request).await?;
            let operation = if method == Method::POST {
                publish_request(&item, id.clone(), &body)?
            } else {
                P::Access {
                    access: access(&body["access"])?,
                    page_id: page_id(&item)?,
                }
            };
            let result = setup.publishing(operation).await?;
            state
                .application
                .library(C::SetPublished {
                    id,
                    published: Some(json!({
                        "page_id": result["page_id"], "url": result["url"], "access": result["access"],
                    })),
                })
                .await?;
            result
        }
        Method::DELETE => {
            setup
                .publishing(P::Unpublish {
                    page_id: page_id(&item)?,
                })
                .await?;
            state
                .application
                .library(C::SetPublished {
                    id,
                    published: None,
                })
                .await?;
            json!({"unpublished": true})
        }
        _ => {
            return Err(HttpError::public(
                405,
                "method_not_allowed",
                "Method not allowed.",
            ));
        }
    };
    envelope(StatusCode::OK, data)
}

fn publish_request(item: &Value, item_id: String, body: &Value) -> Result<P, HttpError> {
    let access = match body.get("access") {
        Some(value) => access(value)?,
        None => "link".to_owned(),
    };
    let source = if item["kind"] == "doc" {
        let html = body["html"]
            .as_str()
            .filter(|html| !html.is_empty())
            .ok_or_else(not_publishable)?;
        PublishSource::Html {
            html: html.to_owned(),
        }
    } else {
        source(item)?
    };
    Ok(P::Publish {
        item_id,
        title: item["title"].as_str().unwrap_or_default().to_owned(),
        source,
        access,
    })
}

async fn share_body(request: Request<Body>) -> Result<Value, HttpError> {
    let bytes = read_body_with_limit(request.into_body(), 25 * 1024 * 1024).await?;
    if bytes.is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_slice(&bytes).map_err(|_| HttpError::invalid_json())
}

fn access(value: &Value) -> Result<String, HttpError> {
    match value.as_str() {
        Some(access @ ("owner" | "link")) => Ok(access.to_owned()),
        _ => Err(HttpError::public(
            400,
            "invalid_request",
            "Invalid share access.",
        )),
    }
}

fn page_id(item: &Value) -> Result<String, HttpError> {
    item["published"]["page_id"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| HttpError::public(404, "not_published", "This item is not published."))
}

fn source(item: &Value) -> Result<PublishSource, HttpError> {
    if let Some(output_id) = item["output"].as_str() {
        return Ok(PublishSource::Output {
            output_id: output_id.to_owned(),
        });
    }

    let file = &item["file"];
    if let (Some(mime), Some(file_id), Some(name)) = (
        file["mime_type"].as_str(),
        file["file_id"].as_str(),
        file["safe_name"].as_str(),
    ) && (mime == "text/html" || mime.starts_with("image/") || mime == "application/pdf")
    {
        return Ok(PublishSource::File {
            file_id: file_id.to_owned(),
            name: name.to_owned(),
        });
    }
    Err(not_publishable())
}

fn not_publishable() -> HttpError {
    HttpError::public(400, "not_publishable", "This item can't be published.")
}

pub(super) async fn route(
    state: Arc<HttpState>,
    request: Request<Body>,
) -> Result<Response, HttpError> {
    let operation = match (request.method(), request.uri().path()) {
        (&Method::GET, "/publishing") => P::Status,
        (&Method::GET, "/publishing/pages") => P::Pages,
        (&Method::DELETE, path) => {
            let encoded = path
                .strip_prefix("/publishing/pages/")
                .filter(|id| !id.is_empty() && !id.contains('/'))
                .ok_or_else(not_found)?;
            let page_id = decode_component(encoded).map_err(|_| not_found())?;
            if page_id.is_empty() || page_id.contains('/') {
                return Err(not_found());
            }
            P::Unpublish { page_id }
        }
        _ => return Err(not_found()),
    };
    envelope(
        StatusCode::OK,
        state.application.setup()?.publishing(operation).await?,
    )
}
