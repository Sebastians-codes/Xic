//! Which renderer the window uses: Vulkan where it can, the CPU otherwise.

/// What `XIC_RENDERER` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preference {
    /// Vulkan if the machine and the host allow it, else the CPU.
    Vulkan,
    Cpu,
}

/// Reads the value of `XIC_RENDERER`.
pub fn preference(value: Option<&str>) -> Result<Preference, String> {
    match value.unwrap_or("") {
        "" | "vulkan" => Ok(Preference::Vulkan),
        "cpu" => Ok(Preference::Cpu),
        other => Err(format!("XIC_RENDERER is vulkan or cpu, not {other:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_the_two_renderers_and_nothing_set() {
        for value in [None, Some(""), Some("vulkan")] {
            assert_eq!(preference(value), Ok(Preference::Vulkan));
        }
        assert_eq!(preference(Some("cpu")), Ok(Preference::Cpu));
    }

    #[test]
    fn rejects_other_values() {
        for value in ["CPU", "gl", "auto "] {
            assert!(preference(Some(value)).is_err(), "{value}");
        }
    }
}
