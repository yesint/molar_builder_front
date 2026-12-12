use gloo_net::http::{Request, Response};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
pub const SERVER_BUSY: &str = "Server busy";

pub fn url(path: &str) -> String {
    format!(
        "{}{path}",
        option_env!("BUILDER_API_ORIGIN")
            .unwrap_or("")
            .trim_end_matches('/')
    )
}
async fn check(r: Result<Response, gloo_net::Error>) -> Result<Response, String> {
    let r = r.map_err(|e| e.to_string())?;
    if r.status() == 429 {
        return Err(SERVER_BUSY.into());
    }
    if !r.ok() {
        let status = r.status();
        let msg = r.json::<Value>().await.unwrap_or_default();
        return Err(msg["error"]
            .as_str()
            .map(String::from)
            .unwrap_or_else(|| format!("Server returned HTTP {status}")));
    }
    Ok(r)
}
pub async fn get<T: DeserializeOwned>(path: &str) -> Result<T, String> {
    check(Request::get(&url(path)).send().await)
        .await?
        .json()
        .await
        .map_err(|e| e.to_string())
}
pub async fn post<T: DeserializeOwned>(
    path: &str,
    body: &impl Serialize,
    key: Option<&str>,
) -> Result<T, String> {
    check(post_response(path, body, key).await)
        .await?
        .json()
        .await
        .map_err(|e| e.to_string())
}
pub async fn balance<T: DeserializeOwned>(token: &str) -> Result<T, String> {
    let path = "/api/credits/balance";
    let body = serde_json::json!({"token": token});
    let mut response = post_response(path, &body, None).await;
    if response.as_ref().is_ok_and(|r| r.status() == 429) {
        gloo_timers::future::TimeoutFuture::new(1000).await;
        response = post_response(path, &body, None).await;
    }
    check(response)
        .await?
        .json()
        .await
        .map_err(|e| e.to_string())
}
pub async fn post_response(
    path: &str,
    body: &impl Serialize,
    key: Option<&str>,
) -> Result<Response, gloo_net::Error> {
    let mut r = Request::post(&url(path));
    if let Some(k) = key {
        r = r.header("X-Builder-Job", k);
    }
    r.json(body)?.send().await
}
pub async fn upload(f: &web_sys::File) -> Result<Vec<crate::model::Upload>, String> {
    let name = f.name();
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    let label: String = name
        .chars()
        .filter(|c| c.is_ascii_graphic() || *c == ' ')
        .collect();
    check(
        Request::post(&url(&format!("/api/upload/{ext}")))
            .header("X-Filename", &label)
            .body(f.clone())
            .map_err(|e| e.to_string())?
            .send()
            .await,
    )
    .await?
    .json()
    .await
    .map_err(|e| e.to_string())
}
pub async fn bytes(path: &str, key: Option<&str>) -> Result<Vec<u8>, String> {
    let mut r = Request::get(&url(path));
    if let Some(k) = key {
        r = r.header("X-Builder-Job", k);
    }
    check(r.send().await)
        .await?
        .binary()
        .await
        .map_err(|e| e.to_string())
}
