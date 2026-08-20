use crate::fb::{Screen, PAPER_PRO, REMARKABLE_2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    Remarkable2,
    PaperPro,
}

impl Model {
    pub const fn profile(self) -> Profile {
        match self {
            Self::Remarkable2 => Profile::REMARKABLE_2,
            Self::PaperPro => Profile::PAPER_PRO,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Remarkable2 => "reMarkable 2",
            Self::PaperPro => "reMarkable Paper Pro",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PenOrientation {
    Direct,
    Rotate270,
}

impl PenOrientation {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Rotate270 => "rotate-270",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Profile {
    model: Model,
    screen: Screen,
    pen_orientation: PenOrientation,
    supports_color: bool,
}

impl Profile {
    pub const REMARKABLE_2: Self = Self {
        model: Model::Remarkable2,
        screen: REMARKABLE_2,
        pen_orientation: PenOrientation::Rotate270,
        supports_color: false,
    };

    pub const PAPER_PRO: Self = Self {
        model: Model::PaperPro,
        screen: PAPER_PRO,
        pen_orientation: PenOrientation::Direct,
        supports_color: true,
    };

    #[cfg(any(feature = "takeover", test))]
    pub(crate) const fn reported(
        model: Model,
        screen: Screen,
        pen_orientation: PenOrientation,
        supports_color: bool,
    ) -> Self {
        Self {
            model,
            screen,
            pen_orientation,
            supports_color,
        }
    }

    pub const fn model(self) -> Model {
        self.model
    }

    pub const fn screen(self) -> Screen {
        self.screen
    }

    pub const fn pen_orientation(self) -> PenOrientation {
        self.pen_orientation
    }

    #[cfg(test)]
    pub const fn supports_color(self) -> bool {
        self.supports_color
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_resolve_to_their_canonical_profiles() {
        assert_eq!(Model::Remarkable2.profile(), Profile::REMARKABLE_2);
        assert_eq!(Model::PaperPro.profile(), Profile::PAPER_PRO);
        assert_eq!(Profile::REMARKABLE_2.screen(), REMARKABLE_2);
        assert_eq!(Profile::PAPER_PRO.screen(), PAPER_PRO);
    }
}
