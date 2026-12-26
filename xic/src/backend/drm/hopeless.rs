//! What is done about displays whose commits the kernel refuses again and
//! again. Pure.

/// A display as this looks at it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Display {
    /// It was refused too often.
    pub hopeless: bool,
    /// It is in a mode the user chose, not its usual one.
    pub chosen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// It shows pictures, or may yet.
    Fine,
    /// It is to go back to its usual mode.
    Back,
    /// It is left alone, as another shows.
    Leave,
    /// None shows anything, and there is nothing left to try.
    End,
}

/// What is to become of `display`, one of `all`.
pub fn judge(display: Display, all: impl Iterator<Item = Display>) -> Verdict {
    let lost = |d: Display| d.hopeless && !d.chosen;
    match display.hopeless {
        false => Verdict::Fine,
        true if display.chosen => Verdict::Back,
        true if all.into_iter().all(lost) => Verdict::End,
        true => Verdict::Leave,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FINE: Display = display(false, false);
    const LOST: Display = display(true, false);
    const TRIED: Display = display(true, true);

    const fn display(hopeless: bool, chosen: bool) -> Display {
        Display { hopeless, chosen }
    }

    fn verdicts(all: &[Display]) -> Vec<Verdict> {
        all.iter().map(|&d| judge(d, all.iter().copied())).collect()
    }

    #[test]
    fn a_mode_the_user_chose_is_given_up_before_the_display_is() {
        assert_eq!(verdicts(&[TRIED]), [Verdict::Back]);
        assert_eq!(verdicts(&[FINE, TRIED]), [Verdict::Fine, Verdict::Back]);
        // One that has another chance keeps the session going.
        assert_eq!(verdicts(&[LOST, TRIED]), [Verdict::Leave, Verdict::Back]);
    }

    #[test]
    fn a_display_in_its_usual_mode_is_left_only_while_another_shows() {
        assert_eq!(verdicts(&[LOST, FINE]), [Verdict::Leave, Verdict::Fine]);
        assert_eq!(verdicts(&[LOST]), [Verdict::End]);
        assert_eq!(verdicts(&[LOST, LOST]), [Verdict::End; 2]);
    }
}
