//! Bounded authenticated REST calls. Paths come from typed client actions,
//! never a redirect, upload response, user-entered address or message.
use super::*;
pub(crate) enum Change {
    Post(Value),
    Patch(Value),
    Delete,
}
pub(crate) fn change(host: &str, token: &str, path: &str, action: Change) -> Result<Value, String> {
    if token.is_empty()
        || !path.starts_with("/api/")
        || path.contains("..")
        || path.contains(['#', '?', '\\'])
    {
        return Err("This action needs a valid session.".into());
    }
    let url = format!("{host}{path}");
    // Checking every installed extension may take several sequential requests
    // on the server. Limit the longer timeout and larger reply to these routes.
    let maintenance = matches!(
        path,
        "/api/admin/extensions/check" | "/api/admin/extensions/apply"
    );
    let client = if maintenance {
        http_for(Duration::from_secs(90))
    } else {
        http()
    };
    let auth = format!("Bearer {token}");
    let mut result = match action {
        Change::Patch(value) => client
            .patch(url)
            .header("Authorization", auth)
            .send_json(value),
        Change::Delete => client.delete(url).header("Authorization", auth).call(),
        Change::Post(value) => client
            .post(url)
            .header("Authorization", auth)
            .send_json(value),
    }
    .map_err(|_| "Couldn’t confirm the change. Refresh before trying again.")?;
    let status = result.status();
    let data: Value = result
        .body_mut()
        .with_config()
        .limit(if maintenance {
            4 * 1024 * 1024
        } else {
            512 * 1024
        })
        .read_json()
        .map_err(|_| "Unexpected response. Refresh to check the change.")?;
    if status.is_success() && !data["error"].is_string() {
        Ok(data)
    } else {
        Err(format!(
            "Haven declined this action (HTTP {}).",
            status.as_u16()
        ))
    }
}
