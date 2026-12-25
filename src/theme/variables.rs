//! A small, bounded reader for Haven's documented colour regions. There
//! is no layout engine, network access or evaluation of CSS functions.
use super::*;

type Variables<'a> = HashMap<&'a str, &'a str>;

fn lookup<'a>(vars: &Variables<'a>, value: &'a str, depth: usize) -> Option<&'a str> {
    if depth > 8 || value.is_empty() {
        return None;
    }
    let Some(call) = value.strip_prefix("var(").and_then(|v| v.strip_suffix(')')) else {
        return Some(value);
    };
    let (k, fallback) = call.split_once(',').unwrap_or((call, ""));
    let name = k.trim();
    if !name.starts_with("--") {
        return None;
    }
    vars.get(name)
        .and_then(|v| lookup(vars, v, depth + 1))
        .or_else(|| lookup(vars, fallback.trim(), depth + 1))
}

pub(super) fn get<'a>(vars: &Variables<'a>, key: &str) -> Option<&'a str> {
    lookup(vars, vars.get(key)?, 0)
}

pub(super) fn regions(p: &mut Palette, vars: &Variables<'_>, css: &str) -> usize {
    let mut count = 0;
    for block in css.split('}') {
        let Some((selectors, body)) = block.rsplit_once('{') else {
            continue;
        };
        // Limit the product of selectors and declarations even for a
        // deliberately enormous comma list.
        let mut region = [false; 3];
        for selector in selectors.split(',').take(25) {
            let Some((prefix, tail)) = selector.trim().rsplit_once("[data-haven-region=") else {
                continue;
            };
            if prefix.contains(':') || prefix.contains('@') {
                continue;
            }
            let Some(tail) = tail.strip_suffix(']') else {
                continue;
            };
            let index = match tail.trim().trim_matches(['"', '\'']) {
                "main" | "message-area" => 0,
                "navigation-sidebar" | "context-sidebar" => 1,
                "server-rail" => 2,
                _ => continue,
            };
            region[index] = true;
        }
        if region == [false; 3] {
            continue;
        }
        for pair in body.split(';') {
            let Some((k, v)) = pair.split_once(':') else {
                continue;
            };
            if v.len() > 180 || !matches!(k.trim(), "background" | "background-color") {
                continue;
            }
            let raw = v.split('!').next().unwrap_or_default().trim();
            let Some(c) = lookup(vars, raw, 0).and_then(color) else {
                continue;
            };
            for (applicable, surface) in
                region.into_iter().zip([&mut p.bg, &mut p.nav, &mut p.rail])
            {
                if applicable {
                    *surface = c;
                    count += 1;
                }
            }
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_regions_resolve_aliased_colours_and_dimensions_but_never_open_urls() {
        let css = r#"
        :root { --tone: #365543; --spacing:.5rem; --led-off:var(--missing,var(--tone));
                --text-primary:white;--radius-sm:var(--spacing);--msg-gap:var(--spacing);
                --a:var(--b); --b:var(--a); --accent-hover:var(--a, #fed); }
        html[data-haven-theme-api="1"] body[data-haven-page="app"] [data-haven-region="navigation-sidebar"] { background:var(--tone) !important; }
        [data-haven-region='message-area'] { background-color: rgb(8,10,12); }
        [data-haven-region="message-area"] .nested { background: white; }
        [data-haven-region="message-area"] { background: url(https://example.invalid/); }
        "#;
        let p = Palette::from_css(css).unwrap();
        assert_eq!(p.nav, hex(0x365543));
        assert_eq!(p.bg, hex(0x080a0c));
        assert_eq!(p.offline, p.nav);
        assert_eq!(p.gap, 8.);
        assert_eq!(p.small_radius, 8);
        assert_eq!(p.accent_hover, hex(0xffeedd));
    }
    #[test]
    fn extras_fall_back_to_the_chosen_palette_and_high_contrast_resets_them() {
        let p=Palette::from_css(":root{--accent:#678;--success:#119922;--text-muted:#bbbbbb;--radius:2px;--border-light:#456;--warning:#fee;}").unwrap();
        assert_eq!(p.accent_hover, p.accent);
        assert_eq!(p.online, p.success);
        assert_eq!(p.offline, p.muted);
        assert_eq!(p.small_radius, 2);
        assert_eq!(p.line_light, hex(0x445566));
        assert_eq!(p.warning, hex(0xffeeee));
        let contrast = p.high_contrast();
        assert_eq!(contrast.online, contrast.success);
        assert_eq!(contrast.offline, contrast.muted);
        assert_ne!(contrast.warning, p.warning);
    }
}
