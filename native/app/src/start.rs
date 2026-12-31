//! What the window shows until the gateway's page is there, and what to do when it can't be.

/// "Starting", or what's wrong with a way to try again. It brings everything it needs.
pub fn page(trouble: Option<&str>) -> String {
    let (title, text, more) = match trouble {
        None => ("Starting", "One moment.".to_string(), String::new()),
        Some(why) => ("claude-nonstop didn't start", escape(why), r#"<button id="again" autofocus>Try again</button>"#.to_string()),
    };
    format!(
        r##"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="color-scheme" content="dark"><title>claude-nonstop</title><style>
html, body {{ margin: 0; height: 100%; background: transparent; }}
body {{ background: rgba(7, 5, 4, 0.7); color: #fff; font: 14px/1.45 "Archivo", "Segoe UI", system-ui, sans-serif; display: grid; place-items: center; user-select: none; -webkit-user-select: none; }}
main {{ display: grid; justify-items: center; gap: 10px; max-width: 420px; padding: 0 24px; text-align: center; }}
svg {{ width: 64px; height: 40px; overflow: visible; margin-bottom: 8px; }}
path {{ fill: none; stroke: #ff7a1a; stroke-width: 3; stroke-linecap: round; }}
.run {{ stroke: #fff; stroke-dasharray: 12 88; animation: run 1.2s linear infinite; opacity: {light}; }}
@keyframes run {{ to {{ stroke-dashoffset: -100; }} }}
@media (prefers-reduced-motion: reduce) {{ .run {{ animation: none; }} }}
h1 {{ margin: 0; font-size: 22px; font-weight: 680; }}
p {{ margin: 0; color: #d8d0c9; }}
button {{ margin-top: 10px; min-height: 40px; padding: 0 18px; border: 0; border-radius: 10px; background: #ff7a1a; color: #000; font: inherit; font-weight: 620; cursor: pointer; }}
button:focus-visible {{ outline: 2px solid #ff9a4d; outline-offset: 2px; }}
#x {{ position: fixed; right: 6px; top: 7px; width: 44px; height: 44px; min-height: 0; margin: 0; padding: 0; display: grid; place-items: center; background: none; color: #fff; }}
#x svg {{ width: 12px; height: 12px; margin: 0; }} #x path {{ stroke: #fff; stroke-width: 1; }}
#bar {{ position: fixed; left: 0; right: 0; top: 0; height: 58px; }}
</style></head><body><div id="bar"></div><main role="status">
<svg viewBox="0 0 26 16" aria-hidden="true"><path d="{loop}"/><path class="run" pathLength="100" d="{loop}"/></svg>
<h1>{title}</h1><p>{text}</p>{more}</main>
<button id="x" aria-label="Close"><svg viewBox="0 0 12 12" aria-hidden="true"><path d="M1 1l10 10M11 1L1 11"/></svg></button>
<script>
var tell = window.__CN_INVOKE__ || function () {{}};
if (window.__CN_WINDOW__ === 'mac') document.getElementById('x').remove(); else document.getElementById('x').onclick = function () {{ tell('close'); }};
document.getElementById('bar').onmousedown = function (e) {{ if (!e.button) tell('drag'); }};
var again = document.getElementById('again'); if (again) again.onclick = function () {{ tell('again'); }};
</script></body></html>"##,
        light = if trouble.is_some() { "0" } else { "0.9" },
        loop = "M13 8C10.5 4.5 9 2.5 6.5 2.5a5.5 5.5 0 0 0 0 11C9 13.5 10.5 11.5 13 8s4-5.5 6.5-5.5a5.5 5.5 0 0 1 0 11C17 13.5 15.5 11.5 13 8Z",
    )
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Opens a web page in the person's own browser.
pub fn browse(url: &str) {
    #[cfg(windows)]
    super::win::open(url);
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

/// Without a web view the page opens in the browser, the way `claude-nonstop ui --browser` does.
pub fn fall_back() {
    let link = gate::address().and_then(|a| {
        let (status, body) = a.request("POST", "/api/app-link", "{}").ok()?;
        (status == 200).then(|| notch_core::json::Json::parse(&body)?.get("url").text().map(str::to_string))?.filter(|l| l.starts_with(&format!("{}/", a.origin())))
    });
    if let Some(l) = link {
        browse(&l);
    }
}

/// Whether the desktop can show through. On Linux only a compositor makes that possible.
pub fn shows_through() -> bool {
    #[cfg(target_os = "linux")]
    {
        use gtk_free::composited;
        composited()
    }
    #[cfg(not(target_os = "linux"))]
    true
}

#[cfg(target_os = "linux")]
mod gtk_free {
    /// Every Wayland desktop composites. On X11 it's asked of the window manager, which owns
    /// this selection when it does; without knowing better, a solid window is always right.
    pub fn composited() -> bool {
        std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_is_wrong_and_nothing_can_be_smuggled_in() {
        let p = page(Some("The port <script>x</script> & more"));
        assert!(p.contains("The port &lt;script&gt;x&lt;/script&gt; &amp; more") && p.contains("Try again"));
        assert!(page(None).contains("Starting") && !page(None).contains("Try again"));
    }
}
