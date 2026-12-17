//! Regenerate `src/proto/` from `proto/**/*.proto`. Run from the repository root:
//! `cargo run --manifest-path tools/protogen/Cargo.toml`

use prost_types::field_descriptor_proto::{Label, Type};

/// Messages TikTok always fills in: generated as plain fields instead of `Option` (field name, type name in Rust).
const REQUIRED: &[(&str, &str)] = &[("user", "data::User"), ("gift", "data::GiftStruct")];

fn main() {
    let files = ["webcast/im.proto"];
    let fds = protox::compile(files, ["proto"]).expect("compile proto");

    let mut cfg = prost_build::Config::new();
    cfg.out_dir("src/proto")
        .include_file("mod.rs")
        .type_attribute(".", "#[derive(::serde::Serialize)]")
        .message_attribute(".", "#[non_exhaustive]");
    let skip = "#[serde(skip_serializing_if = \"crate::ext::is_default\")]";
    for file in &fds.file {
        let pkg = file.package();
        let mut stack: Vec<(String, &prost_types::DescriptorProto)> =
            file.message_type.iter().map(|m| (format!(".{pkg}.{}", m.name()), m)).collect();
        while let Some((path, msg)) = stack.pop() {
            stack.extend(msg.nested_type.iter().map(|m| (format!("{path}.{}", m.name()), m)));
            for f in &msg.field {
                let name = f.name();
                let fpath = format!("{path}.{name}");
                if f.oneof_index.is_some() {
                    continue; // a variant of the oneof enum: field attributes do not apply
                }
                cfg.field_attribute(&fpath, skip);
                let id_like =
                    name == "id" || name.ends_with("_id") || name.ends_with("_ids") || name.ends_with("id_list");
                // Boxed: keeps structs small (inline, `User` alone would be ~13 KB) and breaks cycles.
                if f.r#type() == Type::Message && f.label() != Label::Repeated && !f.type_name().contains("Entry") {
                    cfg.boxed(&fpath);
                }
                if id_like && matches!(f.r#type(), Type::Int64 | Type::Uint64) {
                    let with = if f.label() == Label::Repeated { "ids_as_strings" } else { "as_string" };
                    cfg.field_attribute(&fpath, format!("#[serde(serialize_with = \"crate::ext::{with}\")]"));
                }
            }
        }
    }
    cfg.compile_fds(fds).expect("generate");

    for entry in std::fs::read_dir("src/proto").unwrap().flatten() {
        let path = entry.path();
        let src = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, plain_required(&src)).unwrap();
    }
    // Match the repository's rustfmt.toml, which CI checks.
    std::process::Command::new("cargo").arg("fmt").status().expect("cargo fmt");
}

/// `#[prost(message, optional, boxed, tag = "2")] .. pub user: Option<Box<super::data::User>>`
/// becomes `#[prost(message, required, tag = "2")] .. pub user: super::data::User`.
fn plain_required(src: &str) -> String {
    let mut out = src.to_string();
    for (field, ty) in REQUIRED {
        let head = format!("pub {field}: ::core::option::Option<");
        let mut from = 0;
        while let Some(at) = out[from..].find(&head).map(|i| i + from) {
            // End of the type: the first ',' outside the angle brackets.
            let mut depth = 0i32;
            let mut end = at + head.len();
            depth += 1;
            for (i, c) in out[at + head.len()..].char_indices() {
                match c {
                    '<' => depth += 1,
                    '>' => depth -= 1,
                    ',' if depth == 0 => {
                        end = at + head.len() + i + 1;
                        break;
                    }
                    _ => {}
                }
            }
            let inner: String = out[at + head.len()..end - 1].split_whitespace().collect();
            let inner =
                inner.trim_end_matches(',').strip_suffix('>').unwrap_or(&inner).trim_end_matches(',').to_string();
            let Some(t) = inner.strip_prefix("::prost::alloc::boxed::Box<").and_then(|t| t.strip_suffix('>')) else {
                from = end;
                continue;
            };
            if !t.ends_with(ty) {
                from = end;
                continue;
            }
            let attr = out[..at].rfind("optional, boxed, tag").unwrap();
            let new = format!("pub {field}: {t},");
            out.replace_range(at..end, &new);
            out.replace_range(attr..attr + "optional, boxed, tag".len(), "required, tag");
            from = at;
        }
    }
    out
}
