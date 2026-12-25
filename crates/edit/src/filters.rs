//! The looks behind the filter names.

use crate::Filter;
use crate::grade::Look;

pub fn look(filter: Filter) -> Option<Look> {
    let plain = Look::default();
    Some(match filter {
        Filter::None => return None,
        Filter::Punch => Look { contrast: 0.35, saturation: 0.4, shadows: 0.1, ..plain },
        Filter::Golden => Look {
            warmth: 0.45,
            brightness: 0.12,
            contrast: 0.1,
            saturation: 0.12,
            light_tone: [0.05, 0.015, -0.06],
            dark_tone: [0.02, 0.0, -0.02],
            ..plain
        },
        Filter::Radiate => Look { exposure: 0.2, shadows: 0.4, highlights: 0.15, saturation: 0.3, warmth: 0.1, ..plain },
        Filter::WarmContrast => {
            Look { warmth: 0.35, contrast: 0.45, saturation: 0.08, dark_tone: [0.03, 0.0, -0.03], vignette: 0.15, ..plain }
        }
        Filter::Calm => Look {
            contrast: -0.12,
            saturation: -0.3,
            shadows: 0.2,
            fade: 0.03,
            light_tone: [0.02, 0.01, -0.01],
            dark_tone: [-0.01, 0.01, 0.03],
            ..plain
        },
        Filter::CoolLight => {
            Look { warmth: -0.35, brightness: 0.25, contrast: -0.05, saturation: -0.08, light_tone: [-0.02, 0.0, 0.03], ..plain }
        }
        Filter::VividCool => Look { warmth: -0.35, contrast: 0.25, saturation: 0.4, dark_tone: [-0.02, 0.0, 0.04], ..plain },
        Filter::DramaticCool => Look {
            warmth: -0.35,
            exposure: -0.12,
            contrast: 0.6,
            saturation: -0.4,
            shadows: 0.15,
            vignette: 0.35,
            dark_tone: [-0.03, 0.005, 0.05],
            ..plain
        },
        Filter::BlackWhite => Look { saturation: -1.0, contrast: 0.2, ..plain },
        Filter::Sepia => Look {
            saturation: -1.0,
            contrast: 0.05,
            fade: 0.03,
            dark_tone: [0.09, 0.01, -0.07],
            light_tone: [0.06, 0.005, -0.09],
            paper: [0.0, 0.04, 0.14],
            ..plain
        },
    })
}
