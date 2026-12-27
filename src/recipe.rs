//! A bounded sequence of built-in transformations. Never executes shell commands.
use crate::{
    search,
    tools::{self, Output, Tool},
};
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub enum Step {
    Tool(Tool),
    Replace(String, String, search::Options),
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Library {
    pub macros: Vec<Named<Vec<Step>>>,
    pub rules: Vec<Named<crate::workbench::keyed::Options>>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Named<T> {
    pub name: String,
    pub value: T,
    pub shortcut: Option<u8>,
}

impl Library {
    pub fn assign(&mut self, index: usize, slot: Option<u8>) {
        for item in &mut self.macros {
            if item.shortcut == slot {
                item.shortcut = None
            }
        }
        self.macros[index].shortcut = slot;
    }

    pub fn slot(&self, n: u8) -> Option<usize> {
        self.macros.iter().position(|item| item.shortcut == Some(n))
    }
}

#[derive(Default)]
pub struct Recorder {
    pub steps: Vec<Step>,
    pub active: bool,
    pub waiting: Option<Tool>,
}

impl Recorder {
    pub fn append(&mut self, steps: &[Step]) -> Result<(), &'static str> {
        if self.active || self.waiting.is_some() {
            return Err("Stop recording before combining macros.");
        }
        if self.steps.len() + steps.len() > 32 {
            return Err("Combined macros can have up to 32 steps.");
        }
        self.steps.extend_from_slice(steps);
        Ok(())
    }
    pub fn push(&mut self, step: Step) {
        if self.active && self.steps.len() < 32 {
            self.steps.push(step)
        }
        if self.steps.len() == 32 {
            self.active = false
        }
    }
}

pub fn run(steps: &[Step], source: &str) -> Result<String, String> {
    if source.len() > tools::MAX_BYTES {
        return Err("Choose text up to 2 MiB.".into());
    }
    let mut text = source.to_string();
    for (index, step) in steps.iter().enumerate() {
        let transform = || -> Result<String, String> {
            match step {
                Step::Tool(t) => match tools::transform(*t, &text)? {
                    Output::Replace(value) => Ok(value),
                    _ => Err("A macro step did not return editable text.".into()),
                },
                Step::Replace(query, sub, options) => {
                    let regex = search::pattern(query, *options).map_err(|e| e.to_string())?;
                    search::replace_all(&regex, &text, sub, options.regex)
                        .map(|v| v.0)
                        .map_err(|e| e.to_string())
                }
            }
        };
        text = transform().map_err(|e| format!("Step {} · {e}", index + 1))?;
        if text.len() > tools::MAX_BYTES || text.contains('\0') {
            return Err("The result exceeds 2 MiB or contains binary data.".into());
        }
    }
    Ok(text)
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipe {
    version: u8,
    steps: Vec<Step>,
}

pub fn export(steps: &[Step]) -> Result<String, String> {
    let text = serde_json::to_string_pretty(&Recipe {
        version: 1,
        steps: steps.to_vec(),
    })
    .map_err(|e| e.to_string())?;
    import(&text)?;
    Ok(text)
}

pub fn import(text: &str) -> Result<Vec<Step>, String> {
    if text.len() > 65536 {
        return Err("Recipe exceeds 64 KiB.".into());
    }
    let recipe: Recipe = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if recipe.version != 1 || !(1..=32).contains(&recipe.steps.len()) {
        return Err("Expected version 1 with 1 to 32 steps.".into());
    }
    for step in &recipe.steps {
        match step {
            Step::Tool(Tool::JsonValidate | Tool::Sha256) => {
                return Err("Use text transformations only.".into());
            }
            Step::Replace(q, r, options) => {
                if q.is_empty() || q.contains('\0') || r.contains('\0') {
                    return Err("Invalid search or replacement.".into());
                }
                search::pattern(q, *options).map_err(|e| e.to_string())?;
            }
            _ => (),
        }
    }
    Ok(recipe.steps)
}

#[cfg(test)]
mod tests {
    #[test]
    fn recipe_roundtrip_only_accepts_known_steps() {
        let steps = vec![Step::Tool(Tool::Uppercase)];
        let decoded = import(&export(&steps).unwrap()).unwrap();
        assert_eq!(run(&decoded, "sample").unwrap(), "SAMPLE");
        assert!(import(r#"{"version":1,"steps":[{"Shell":"test"}]}"#).is_err());
        assert!(export(&vec![Step::Tool(Tool::Uppercase); 33]).is_err());
    }

    use super::*;
    #[test]
    fn append_preserves_steps_on_overflow() {
        let mut recorder = Recorder::default();
        let step = Step::Replace("cat".into(), "dog".into(), Default::default());
        recorder.append(&vec![step.clone(); 31]).unwrap();
        assert!(recorder.append(&[step.clone(), step]).is_err());
        assert_eq!(recorder.steps.len(), 31);
    }
    #[test]
    fn steps_remain_ordered_and_preserve_the_input_on_failure() {
        let mut steps = vec![
            Step::Replace("b".into(), "x".into(), search::Options::default()),
            Step::Tool(Tool::Uppercase),
        ];
        let input = "a b";
        assert_eq!(run(&steps, input).unwrap(), "A X");
        steps.push(Step::Tool(Tool::JsonFormat));
        assert!(run(&steps, input).is_err());
        assert_eq!(input, "a b");
    }
}

#[cfg(test)]
mod saved_tests {
    use super::*;
    #[test]
    fn old_session_defaults_and_named_commands_round_trip() {
        let mut session: crate::session::Session = serde_json::from_str("{}").unwrap();
        let lib = &mut session.library;
        for name in ["First", "Second"] {
            lib.macros.push(Named {
                name: name.into(),
                value: vec![Step::Tool(Tool::Uppercase)],
                shortcut: None,
            });
        }
        lib.assign(0, Some(3));
        lib.assign(1, Some(3));
        lib.rules.push(Named {
            name: "Orders".into(),
            value: crate::workbench::keyed::Options {
                delimiter: Some(b','),
                path: String::new(),
                key: "orderId".into(),
                ignore: "timestamp".into(),
            },
            shortcut: None,
        });
        let restored: crate::session::Session =
            serde_json::from_slice(&serde_json::to_vec(&session).unwrap()).unwrap();
        assert_eq!(restored.library.slot(3), Some(1));
        assert_eq!(restored.library.macros[0].shortcut, None);
        assert_eq!(
            run(&restored.library.macros[1].value, "invoice").unwrap(),
            "INVOICE"
        );
        assert!(restored.library.rules[0].value == session.library.rules[0].value);
    }
}
