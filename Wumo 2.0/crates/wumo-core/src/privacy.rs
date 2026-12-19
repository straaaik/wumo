//! Политика допуска данных истории без обращения к буферу Windows.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum Kind {
    Text = 1,
    Image = 2,
    Files = 4,
    Other = 8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Category {
    Text = 1,
    Images = 2,
    Files = 4,
    Other = 8,
    Links = 16,
}

impl Category {
    pub fn kind(self) -> Kind {
        match self {
            Self::Text | Self::Links => Kind::Text,
            Self::Images => Kind::Image,
            Self::Files => Kind::Files,
            Self::Other => Kind::Other,
        }
    }
}

/// Категория текстовой записи определяется источником после классификации.
/// Неизвестная категория, недоступный флаг или смена номера запрещают захват.
#[derive(Clone, Copy, Default)]
pub struct Policy {
    pub enabled: bool,
    pub keep: bool,
    pub types: u8,
    pub exclusions: u8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SourcePermission {
    Allowed,
    Excluded,
    Unknown,
}

impl SourcePermission {
    pub fn from_flags(excluded: bool, inclusion: Option<&[u8]>) -> Self {
        if excluded {
            return Self::Excluded;
        }
        match inclusion {
            None => Self::Allowed,
            Some([0, 0, 0, 0, ..]) => Self::Excluded,
            Some([_, _, _, _, ..]) => Self::Allowed,
            _ => Self::Unknown,
        }
    }
}

impl Policy {
    pub fn allows(self, category: Option<Category>, permission: SourcePermission) -> bool {
        self.enabled
            && permission == SourcePermission::Allowed
            && category.is_some_and(|c| {
                self.types & (c.kind() as u8) != 0 && self.exclusions & (c as u8) == 0
            })
    }
}
