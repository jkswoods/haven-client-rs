//! Display the server's original agreement as plain, selectable text.
use crate::{eg, protocol, s, theme::bold, App};
use std::sync::mpsc;
#[derive(Default)]
pub struct Agreement {
    open: bool,
    text: String,
    rx: Option<mpsc::Receiver<String>>,
}
fn plain(input: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for c in input.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            _ if !tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}
fn get(host: &str) -> Result<String, String> {
    let config = protocol::get_json(host, "/api/public-config", None)?;
    let terms = s(&config, "custom_tos").trim();
    let mut output = if terms.is_empty() {
        String::new()
    } else {
        format!("Server terms\n\n{terms}\n\n")
    };
    let mut req = protocol::http()
        .get(format!("{host}/"))
        .call()
        .map_err(|_| "Unable to retrieve server terms.")?;
    let raw = req
        .body_mut()
        .with_config()
        .limit(2097152)
        .read_to_string()
        .map_err(|_| "Could not read this server’s agreement.")?;
    if let Some((_, tail)) = raw.split_once("data-i18n-html=\"auth.eula.terms_body\">") {
        if let Some((body, _)) = tail.split_once("</div>") {
            output.push_str(&plain(body));
            return Ok(output);
        }
    }
    output.push_str("This server uses a different terms format. Review its terms with your administrator before accepting.");
    Ok(output)
}
impl App {
    pub fn terms_button(&mut self, ui: &mut eg::Ui) {
        if crate::widgets::hand(ui.link("Read server and Haven terms")).clicked() {
            self.agreement.open = true;
            self.agreement.text = "Loading…".into();
            match crate::joining::target(&self.host) {
                Ok((host, _)) => {
                    let (tx, rx) = mpsc::channel();
                    self.agreement.rx = Some(rx);
                    std::thread::spawn(move || {
                        let _ = tx.send(get(&host).unwrap_or_else(|e| e));
                    });
                }
                Err(e) => self.agreement.text = e,
            }
        }
    }
    pub fn terms_dialog(&mut self, ctx: &eg::Context) {
        if !self.agreement.open {
            return;
        }
        if let Some(rx) = self.agreement.rx.as_ref() {
            if let Ok(text) = rx.try_recv() {
                self.agreement.text = text;
                self.agreement.rx = None;
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let window = eg::Modal::new("terms".into()).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 100.).min(650.));
            ui.label(bold("Terms of service", 22.));
            eg::ScrollArea::vertical()
                .max_height(ctx.content_rect().height() - 175.)
                .show(ui, |ui| {
                    ui.add(eg::Label::new(&self.agreement.text).wrap().selectable(true));
                });
            ui.button("Close").clicked()
        });
        if window.should_close() || window.inner {
            self.agreement.open = false;
            self.agreement.rx = None;
        }
    }
}
