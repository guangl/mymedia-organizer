#[cfg(unix)]
use media_organizer_core::disk;
use media_organizer_core::{
    assess,
    naming::{component, expand, validate_template},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::HashMap, error::Error, fs, path::Path};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Plan {
        template: String,
        fields: HashMap<String, String>,
    },
    Assess {
        files: Vec<Value>,
        kind: String,
    },
}

pub fn process(input: Request) -> Result<Value, &'static str> {
    match input {
        Request::Assess { files, kind } => {
            if !files.iter().all(Value::is_object) {
                return Err("invalid file record");
            }
            let mut group = json!({"files":files,"kind":kind});
            assess(&mut group);
            Ok(group)
        }
        Request::Plan { template, fields } => {
            validate_template(&template)?;
            component(fields.get("title").ok_or("missing title")?)?;
            let mut names = Vec::new();
            for part in template
                .strip_prefix("{flat}")
                .unwrap_or(&template)
                .split('/')
            {
                let name = expand(part, |key| fields.get(key).map_or("", String::as_str))?;
                names.push(component(name.trim())?.to_owned());
            }
            Ok(json!({"path":names.join("/")}))
        }
    }
}

// Only a local caller can write. Hard links never replace an existing destination.
pub fn local(args: &[String]) -> Result<Value, Box<dyn Error>> {
    let [action, source, name] = args else {
        return Err("usage: mymedia-organizer preview|link|rename FILE NEW_NAME".into());
    };
    let path = Path::new(source);
    if !path.symlink_metadata()?.is_file() {
        return Err("expected a regular file".into());
    }
    let target = path.with_file_name(component(name)?);
    match action.as_str() {
        #[cfg(unix)]
        "rename" => {
            // Resolve the parent only. Never dereference a symlink in place of the source.
            let absolute = std::path::absolute(path)?;
            let parent = absolute
                .parent()
                .ok_or("missing directory")?
                .canonicalize()?;
            let source = parent.join(absolute.file_name().ok_or("missing filename")?);
            let receipt = disk::rename(&source, name)?;
            return Ok(json!({"target":receipt.path,"renamed":true}));
        }
        "link" => fs::hard_link(path, &target)?,
        "preview" => {}
        _ => return Err("unknown action".into()),
    }
    Ok(json!({"target":target,"linked":action=="link"}))
}
