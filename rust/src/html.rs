// Copyright 2026 Roy Woods
// Research and non-clinical use only. Synthetic data only.

use std::collections::HashMap;

use minijinja::{context, Environment, Value};
use regex::Regex;

#[derive(Clone, Debug)]
pub struct Markup(String);

impl Markup {
    pub fn new(html: impl Into<String>) -> Self {
        Self(html.into())
    }

    pub fn empty() -> Self {
        Self(String::new())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Markup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone)]
pub enum Slot {
    Text(String),
    Html(Markup),
}

impl From<&str> for Slot {
    fn from(value: &str) -> Self {
        Self::Text(value.to_string())
    }
}

impl From<String> for Slot {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl From<Markup> for Slot {
    fn from(value: Markup) -> Self {
        Self::Html(value)
    }
}

impl From<&Markup> for Slot {
    fn from(value: &Markup) -> Self {
        Self::Html(value.clone())
    }
}

pub fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn render(template: &str, slots: &[(&str, Slot)]) -> Result<Markup, String> {
    let map: HashMap<&str, &Slot> = slots.iter().map(|(k, v)| (*k, v)).collect();
    let re = Regex::new(r"\{([a-z_][a-z0-9_]*)\}").expect("field");
    let mut missing = None;
    let rendered = re.replace_all(template, |caps: &regex::Captures| {
        let name = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        match map.get(name) {
            Some(Slot::Html(m)) => m.0.clone(),
            Some(Slot::Text(t)) => escape(t),
            None => {
                missing = Some(name.to_string());
                String::new()
            }
        }
    });
    if let Some(name) = missing {
        return Err(name);
    }
    Ok(Markup(rendered.into_owned()))
}

pub fn join(parts: &[Markup]) -> Markup {
    Markup(parts.iter().map(|p| p.0.as_str()).collect::<String>())
}

pub fn when(value: Option<&str>) -> String {
    match value {
        None => String::new(),
        Some(v) => {
            let head = if v.len() > 19 { &v[..19] } else { v };
            head.replace('T', " ")
        }
    }
}

pub fn link(href: &str, text: &str, query: &[(&str, String)]) -> Result<Markup, String> {
    if !href.starts_with('/') || href.starts_with("//") {
        return Err("links must be same-origin paths".into());
    }
    let mut href = href.to_string();
    let mut ser = form_urlencoded::Serializer::new(String::new());
    let mut any = false;
    for (k, v) in query {
        if !v.is_empty() {
            ser.append_pair(k, v);
            any = true;
        }
    }
    if any {
        href.push('?');
        href.push_str(&ser.finish());
    }
    render(
        "<a href=\"{href}\">{text}</a>",
        &[
            ("href", Slot::Text(href)),
            ("text", Slot::Text(text.to_string())),
        ],
    )
}

pub fn table(headers: &[&str], rows: &[Vec<Slot>], caption: &str) -> Markup {
    let head = join(
        &headers
            .iter()
            .map(|h| {
                render(
                    "<th scope=\"col\">{h}</th>",
                    &[("h", Slot::Text((*h).to_string()))],
                )
                .unwrap_or(Markup::empty())
            })
            .collect::<Vec<_>>(),
    );
    let mut body_parts = Vec::new();
    for row in rows {
        let cells = join(
            &row.iter()
                .map(|c| render("<td>{c}</td>", &[("c", c.clone())]).unwrap_or(Markup::empty()))
                .collect::<Vec<_>>(),
        );
        body_parts.push(
            render("<tr>{cells}</tr>", &[("cells", Slot::Html(cells))]).unwrap_or(Markup::empty()),
        );
    }
    let body = if body_parts.is_empty() {
        let n = if headers.is_empty() { 1 } else { headers.len() };
        render(
            "<tr><td colspan=\"{n}\">No records.</td></tr>",
            &[("n", Slot::Text(n.to_string()))],
        )
        .unwrap_or(Markup::empty())
    } else {
        join(&body_parts)
    };
    let cap = if caption.is_empty() {
        Markup::empty()
    } else {
        render(
            "<caption>{c}</caption>",
            &[("c", Slot::Text(caption.to_string()))],
        )
        .unwrap_or(Markup::empty())
    };
    render(
        "<div class=\"table-wrap\"><table>{cap}<thead><tr>{head}</tr></thead><tbody>{body}</tbody></table></div>",
        &[
            ("cap", Slot::Html(cap)),
            ("head", Slot::Html(head)),
            ("body", Slot::Html(body)),
        ],
    )
    .unwrap_or(Markup::empty())
}

pub fn definition_list(items: &[(&str, String)]) -> Markup {
    let rows = join(
        &items
            .iter()
            .map(|(k, v)| {
                render(
                    "<dt>{k}</dt><dd>{v}</dd>",
                    &[
                        ("k", Slot::Text((*k).to_string())),
                        ("v", Slot::Text(v.clone())),
                    ],
                )
                .unwrap_or(Markup::empty())
            })
            .collect::<Vec<_>>(),
    );
    render(
        "<div class=\"card\"><dl>{rows}</dl></div>",
        &[("rows", Slot::Html(rows))],
    )
    .unwrap_or(Markup::empty())
}

pub fn layout(
    page_title: &str,
    app_title: &str,
    nav: &Markup,
    account: &Markup,
    banner: &str,
    flash: &Markup,
    content: &Markup,
) -> String {
    let mut env = Environment::new();
    env.add_template("layout", include_str!("../templates/layout.html"))
        .expect("layout template");
    let tmpl = env.get_template("layout").expect("layout");
    tmpl.render(context! {
        page_title => Value::from_safe_string(escape(page_title)),
        app_title => Value::from_safe_string(escape(app_title)),
        nav => Value::from_safe_string(nav.0.clone()),
        account => Value::from_safe_string(account.0.clone()),
        banner => Value::from_safe_string(escape(banner)),
        flash => Value::from_safe_string(flash.0.clone()),
        content => Value::from_safe_string(content.0.clone()),
    })
    .unwrap_or_else(|_| String::from("<!-- render error -->"))
}

pub fn textarea(name: &str, label: &str, required: bool, maxlength: usize) -> Markup {
    let req = if required {
        Markup::new(" required")
    } else {
        Markup::empty()
    };
    render(
        "<label for=\"f-{name}\">{label}</label><textarea id=\"f-{name}\" name=\"{name}\" maxlength=\"{maxlength}\"{req}></textarea>",
        &[
            ("name", Slot::Text(name.into())),
            ("label", Slot::Text(label.into())),
            ("maxlength", Slot::Text(maxlength.to_string())),
            ("req", Slot::Html(req)),
        ],
    )
    .unwrap_or(Markup::empty())
}

pub fn text_input_value(
    name: &str,
    label: &str,
    value: &str,
    kind: &str,
    required: bool,
    maxlength: usize,
) -> Markup {
    let req = if required {
        Markup::new(" required")
    } else {
        Markup::empty()
    };
    render(
        "<label for=\"f-{name}\">{label}</label><input id=\"f-{name}\" name=\"{name}\" type=\"{kind}\" value=\"{value}\" maxlength=\"{maxlength}\"{req}>",
        &[
            ("name", Slot::Text(name.into())),
            ("label", Slot::Text(label.into())),
            ("kind", Slot::Text(kind.into())),
            ("value", Slot::Text(value.into())),
            ("maxlength", Slot::Text(maxlength.to_string())),
            ("req", Slot::Html(req)),
        ],
    )
    .unwrap_or(Markup::empty())
}

pub fn text_input(name: &str, label: &str, kind: &str, required: bool, maxlength: usize) -> Markup {
    let req = if required {
        Markup::new(" required")
    } else {
        Markup::empty()
    };
    render(
        "<label for=\"f-{name}\">{label}</label><input id=\"f-{name}\" name=\"{name}\" type=\"{kind}\" value=\"{value}\" maxlength=\"{maxlength}\"{req}>",
        &[
            ("name", Slot::Text(name.into())),
            ("label", Slot::Text(label.into())),
            ("kind", Slot::Text(kind.into())),
            ("value", Slot::Text(String::new())),
            ("maxlength", Slot::Text(maxlength.to_string())),
            ("req", Slot::Html(req)),
        ],
    )
    .unwrap_or(Markup::empty())
}

pub fn select(name: &str, label: &str, options: &[(&str, &str)], selected: &str) -> Markup {
    let opts = join(
        &options
            .iter()
            .map(|(v, t)| {
                let sel = if *v == selected {
                    Markup::new(" selected")
                } else {
                    Markup::empty()
                };
                render(
                    "<option value=\"{v}\"{sel}>{t}</option>",
                    &[
                        ("v", Slot::Text((*v).into())),
                        ("t", Slot::Text((*t).into())),
                        ("sel", Slot::Html(sel)),
                    ],
                )
                .unwrap_or(Markup::empty())
            })
            .collect::<Vec<_>>(),
    );
    render(
        "<label for=\"f-{name}\">{label}</label><select id=\"f-{name}\" name=\"{name}\">{opts}</select>",
        &[
            ("name", Slot::Text(name.into())),
            ("label", Slot::Text(label.into())),
            ("opts", Slot::Html(opts)),
        ],
    )
    .unwrap_or(Markup::empty())
}

pub fn csrf_field(csrf: &str) -> Markup {
    render(
        "<input type=\"hidden\" name=\"csrf\" value=\"{csrf}\">",
        &[("csrf", Slot::Text(csrf.into()))],
    )
    .unwrap_or(Markup::empty())
}

pub fn post_form(
    action: &str,
    csrf: &str,
    inner: &Markup,
    button: &str,
    css: &str,
    confirm_reason: bool,
) -> Markup {
    let uid = action
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    let confirm = if confirm_reason {
        render(
            "<label for=\"reason-{uid}\">{reason_label}</label><textarea id=\"reason-{uid}\" name=\"reason\" required maxlength=\"2000\"></textarea><p class=\"check\"><input type=\"checkbox\" id=\"confirm-{uid}\" name=\"confirm\" value=\"yes\" required> <label for=\"confirm-{uid}\">I have reviewed the evidence and confirm this action.</label></p>",
            &[
                ("uid", Slot::Text(uid)),
                ("reason_label", Slot::Text("Reason (required)".into())),
            ],
        )
        .unwrap_or(Markup::empty())
    } else {
        Markup::empty()
    };
    render(
        "<form method=\"post\" action=\"{action}\">{csrf}{inner}{confirm}<button type=\"submit\" class=\"{css}\">{button}</button></form>",
        &[
            ("action", Slot::Text(action.into())),
            ("csrf", Slot::Html(csrf_field(csrf))),
            ("inner", Slot::Html(inner.clone())),
            ("confirm", Slot::Html(confirm)),
            ("css", Slot::Text(css.into())),
            ("button", Slot::Text(button.into())),
        ],
    )
    .unwrap_or(Markup::empty())
}

pub fn get_form(action: &str, inner: &Markup, button: &str) -> Markup {
    render(
        "<form method=\"get\" action=\"{action}\" role=\"search\">{inner}<button type=\"submit\">{button}</button></form>",
        &[
            ("action", Slot::Text(action.into())),
            ("inner", Slot::Html(inner.clone())),
            ("button", Slot::Text(button.into())),
        ],
    )
    .unwrap_or(Markup::empty())
}

pub fn hidden(name: &str, value: &str) -> Markup {
    render(
        "<input type=\"hidden\" name=\"{name}\" value=\"{value}\">",
        &[
            ("name", Slot::Text(name.into())),
            ("value", Slot::Text(value.into())),
        ],
    )
    .unwrap_or(Markup::empty())
}

pub const BASE_CSS: &str = include_str!("../static/ui.css");
