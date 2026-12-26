use super::words;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Holds {
    Truth,
    Number,
    Anything,
}

pub struct Binding<'source> {
    pub name: &'source str,
    pub holds: Holds,
    pub is_loop_counter: bool,
    pub is_bare_field: bool,
}

impl<'source> Binding<'source> {
    pub fn of(name: &'source str) -> Self {
        Self { name, holds: Holds::Anything, is_loop_counter: false, is_bare_field: false }
    }

    pub fn holding(self, holds: Holds) -> Self {
        Self { holds, ..self }
    }

    pub fn counting(self, is_loop_counter: bool) -> Self {
        Self { is_loop_counter, ..self }
    }

    pub fn is_vague(&self) -> bool {
        let is_counter = self.is_loop_counter && ["i", "j"].contains(&self.name);
        !self.is_bare_field && !is_counter && (words::is_vague(self.name) || words::is_single_letter(self.name))
    }

    pub fn hides_its_truth(&self) -> bool {
        self.holds == Holds::Truth && !words::asserts(self.name)
    }

    pub fn hides_its_unit(&self) -> bool {
        self.holds == Holds::Number && words::is_duration_without_a_unit(self.name)
    }
}
