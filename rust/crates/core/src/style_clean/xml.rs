//! A small editable XML tree for the style cleaner. roxmltree (used by the
//! importer) is read-only, and the cleaner rewrites `document.xml` and
//! `styles.xml` in place, so this parses with roxmltree and copies into an
//! owned tree that keeps the source's raw text, comments and prefixes and
//! writes them back as they were.

use std::fmt::Write as _;

pub const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

#[derive(Clone, Debug)]
pub enum XNode {
    Elem(Elem),
    /// Raw source text (still escaped, may include CDATA).
    Text(String),
    /// A comment or processing instruction, raw.
    Other(String),
}

#[derive(Clone, Debug)]
pub struct Attr {
    /// Qualified name as written (`w:val`, `xmlns:w`, `Id`).
    pub qname: String,
    pub ns: Option<String>,
    pub local: String,
    /// Unescaped value.
    pub value: String,
}

#[derive(Clone, Debug)]
pub struct Elem {
    pub qname: String,
    pub ns: Option<String>,
    pub local: String,
    pub attrs: Vec<Attr>,
    pub children: Vec<XNode>,
}

impl Elem {
    /// A new element in the WordprocessingML namespace, written with prefix `wp`.
    pub fn new_w(wp: &str, local: &str) -> Elem {
        Elem { qname: qualify(wp, local), ns: Some(W_NS.into()), local: local.into(), attrs: Vec::new(), children: Vec::new() }
    }

    pub fn is_w(&self, local: &str) -> bool {
        self.local == local && self.ns.as_deref() == Some(W_NS)
    }

    /// `getAttributeNS(W, local) ?? getAttribute('w:' + local)`.
    pub fn w_attr(&self, local: &str) -> Option<&str> {
        let by_ns = self.attrs.iter().find(|a| a.local == local && a.ns.as_deref() == Some(W_NS));
        by_ns
            .or_else(|| self.attrs.iter().find(|a| a.qname == format!("w:{local}")))
            .map(|a| a.value.as_str())
    }

    /// `setAttributeNS(W, 'w:' + local, val)`.
    pub fn set_w_attr(&mut self, wp: &str, local: &str, val: &str) {
        if let Some(a) = self.attrs.iter_mut().find(|a| a.local == local && a.ns.as_deref() == Some(W_NS)) {
            a.value = val.into();
            return;
        }
        self.attrs.push(Attr { qname: qualify(wp, local), ns: Some(W_NS.into()), local: local.into(), value: val.into() });
    }

    pub fn child(&self, local: &str) -> Option<&Elem> {
        self.children.iter().find_map(|c| match c {
            XNode::Elem(e) if e.is_w(local) => Some(e),
            _ => None,
        })
    }

    pub fn child_mut(&mut self, local: &str) -> Option<&mut Elem> {
        self.children.iter_mut().find_map(|c| match c {
            XNode::Elem(e) if e.is_w(local) => Some(e),
            _ => None,
        })
    }

    pub fn child_index(&self, local: &str) -> Option<usize> {
        self.children.iter().position(|c| matches!(c, XNode::Elem(e) if e.is_w(local)))
    }

    /// Get-or-create a direct child, inserting it as the FIRST child.
    pub fn ensure_first_child(&mut self, wp: &str, local: &str) -> &mut Elem {
        let i = match self.child_index(local) {
            Some(i) => i,
            None => {
                self.children.insert(0, XNode::Elem(Elem::new_w(wp, local)));
                0
            }
        };
        match &mut self.children[i] {
            XNode::Elem(e) => e,
            _ => unreachable!(),
        }
    }

    /// Remove every direct child with this local name.
    pub fn remove_children(&mut self, local: &str) {
        self.children.retain(|c| !matches!(c, XNode::Elem(e) if e.is_w(local)));
    }

    /// Whether any descendant (not self) has this local name.
    pub fn has_descendant(&self, local: &str) -> bool {
        self.children.iter().any(|c| match c {
            XNode::Elem(e) => e.is_w(local) || e.has_descendant(local),
            _ => false,
        })
    }

    /// Concatenated `textContent` of every `w:<local>` descendant.
    pub fn descendant_text(&self, local: &str, out: &mut String) {
        for c in &self.children {
            if let XNode::Elem(e) = c {
                if e.is_w(local) {
                    e.text_content(out);
                } else {
                    e.descendant_text(local, out);
                }
            }
        }
    }

    pub fn text_content(&self, out: &mut String) {
        for c in &self.children {
            match c {
                XNode::Text(t) => out.push_str(&unescape(t)),
                XNode::Elem(e) => e.text_content(out),
                XNode::Other(_) => {}
            }
        }
    }

    /// Rewrite the prefix of every W-namespace element/attribute to `wp`.
    pub fn reprefix_w(&mut self, wp: &str) {
        if self.ns.as_deref() == Some(W_NS) {
            self.qname = qualify(wp, &self.local);
        }
        for a in &mut self.attrs {
            if a.ns.as_deref() == Some(W_NS) {
                a.qname = qualify(wp, &a.local);
            }
        }
        for c in &mut self.children {
            if let XNode::Elem(e) = c {
                e.reprefix_w(wp);
            }
        }
    }

    fn write(&self, out: &mut String) {
        out.push('<');
        out.push_str(&self.qname);
        for a in &self.attrs {
            let _ = write!(out, " {}=\"{}\"", a.qname, escape_attr(&a.value));
        }
        if self.children.is_empty() {
            out.push_str("/>");
            return;
        }
        out.push('>');
        for c in &self.children {
            match c {
                XNode::Elem(e) => e.write(out),
                XNode::Text(t) | XNode::Other(t) => out.push_str(t),
            }
        }
        out.push_str("</");
        out.push_str(&self.qname);
        out.push('>');
    }
}

fn qualify(prefix: &str, local: &str) -> String {
    if prefix.is_empty() {
        local.to_string()
    } else {
        format!("{prefix}:{local}")
    }
}

#[derive(Clone, Debug)]
pub struct XDoc {
    /// Everything before the root element, raw (XML declaration, comments).
    pub prolog: String,
    pub root: Elem,
    /// Everything after the root element, raw.
    pub epilog: String,
    /// The prefix the root binds to the W namespace (`w` when none).
    pub wp: String,
}

impl XDoc {
    pub fn parse(src: &str) -> Result<XDoc, String> {
        let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
        let doc = roxmltree::Document::parse_with_options(src, opts).map_err(|e| e.to_string())?;
        let root = doc.root_element();
        let r = root.range();
        let prolog = src[..r.start].to_string();
        let epilog = src[r.end..].to_string();
        let wp = root.lookup_prefix(W_NS).unwrap_or("w").to_string();
        let root = convert(src, root, None);
        Ok(XDoc { prolog, root, epilog, wp })
    }

    pub fn serialize(&self) -> String {
        let mut out = String::with_capacity(1 << 16);
        if self.prolog.trim_start().starts_with("<?xml") {
            out.push_str(&self.prolog);
        } else {
            out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n");
            out.push_str(&self.prolog);
        }
        self.root.write(&mut out);
        out.push_str(&self.epilog);
        out
    }
}

fn convert(src: &str, node: roxmltree::Node, parent: Option<roxmltree::Node>) -> Elem {
    let start = node.range().start + 1;
    let rest = &src[start..];
    let end = rest.find(|c: char| c.is_whitespace() || c == '/' || c == '>').unwrap_or(rest.len());
    let qname = rest[..end].to_string();
    let tag = node.tag_name();
    let mut attrs = Vec::new();
    // Namespace declarations new at this element.
    let parent_ns: Vec<(Option<&str>, &str)> =
        parent.map(|p| p.namespaces().map(|n| (n.name(), n.uri())).collect()).unwrap_or_default();
    for n in node.namespaces() {
        if n.name() == Some("xml") || parent_ns.contains(&(n.name(), n.uri())) {
            continue;
        }
        let q = match n.name() {
            Some(p) => format!("xmlns:{p}"),
            None => "xmlns".to_string(),
        };
        attrs.push(Attr { qname: q, ns: None, local: String::new(), value: n.uri().to_string() });
    }
    for a in node.attributes() {
        attrs.push(Attr {
            qname: src[a.range_qname()].to_string(),
            ns: a.namespace().map(str::to_string),
            local: a.name().to_string(),
            value: a.value().to_string(),
        });
    }
    let mut children = Vec::new();
    for c in node.children() {
        match c.node_type() {
            roxmltree::NodeType::Element => children.push(XNode::Elem(convert(src, c, Some(node)))),
            roxmltree::NodeType::Text => children.push(XNode::Text(src[c.range()].to_string())),
            roxmltree::NodeType::Comment | roxmltree::NodeType::PI => children.push(XNode::Other(src[c.range()].to_string())),
            roxmltree::NodeType::Root => {}
        }
    }
    Elem { qname, ns: tag.namespace().map(str::to_string), local: tag.name().to_string(), attrs, children }
}

pub fn escape_attr(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\n' => o.push_str("&#10;"),
            '\r' => o.push_str("&#13;"),
            '\t' => o.push_str("&#9;"),
            c => o.push(c),
        }
    }
    o
}

/// Decode raw source text: entities and CDATA sections.
pub fn unescape(raw: &str) -> String {
    if !raw.contains('&') && !raw.contains("<![CDATA[") {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("<![CDATA[") {
            let end = r.find("]]>").unwrap_or(r.len());
            out.push_str(&r[..end]);
            rest = r.get(end + 3..).unwrap_or("");
        } else if rest.starts_with('&') {
            let end = rest.find(';');
            let decoded = end.and_then(|e| {
                let ent = &rest[1..e];
                let c = match ent {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                        u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
                    }
                    _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
                    _ => None,
                };
                c.map(|c| (c, e))
            });
            match decoded {
                Some((c, e)) => {
                    out.push(c);
                    rest = &rest[e + 1..];
                }
                None => {
                    out.push('&');
                    rest = &rest[1..];
                }
            }
        } else {
            let next = rest.find(['&', '<']).unwrap_or(rest.len()).max(1);
            out.push_str(&rest[..next]);
            rest = &rest[next..];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_raw() {
        let src = "<?xml version=\"1.0\"?>\n<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><!-- c --><w:body><w:p><w:r><w:t xml:space=\"preserve\">a &amp; b</w:t></w:r></w:p></w:body></w:document>";
        let d = XDoc::parse(src).unwrap();
        assert_eq!(d.serialize(), src);
        let mut s = String::new();
        d.root.descendant_text("t", &mut s);
        assert_eq!(s, "a & b");
    }

    #[test]
    fn unescapes() {
        assert_eq!(unescape("x &#x41;&#66; &bogus <![CDATA[<y>]]>"), "x AB &bogus <y>");
    }
}
