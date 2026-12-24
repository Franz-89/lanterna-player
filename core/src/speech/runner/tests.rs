//! The runner over a fake application; what it starts is covered through the drivers of the features.

use super::*;
use crate::speech::CpuCheck;
use crate::speech::model_policy::{GIB, Gpu};
use crate::speech::platform::fake::{Fake, Reply, hardware};
use crate::speech::runtime::{Engine, Resolution};

/// Nothing is recognized here.
fn silent(_: &str) -> Reply {
    Reply::Crash
}

#[test]
fn what_this_computer_can_do_comes_from_its_hardware_its_engine_and_its_files() {
    let models = PathBuf::from("/no/models");
    let look = |fake: &Fake, verdicts: &Verdicts| {
        local_engine(fake, &models, TranslationChoice::Auto, verdicts)
    };
    let fake = Fake::new(silent);
    let local = look(&fake, &Verdicts::default());
    assert!(!local.unavailable && !local.ready && !local.calibrates && local.definitive);

    // Without a card the processor has to prove itself first.
    let mut fake = Fake::new(silent);
    fake.hardware = hardware(Gpu::None, 0);
    let exe = PathBuf::from("/engine/server");
    fake.engine = Resolution::Found(Engine { exe, gpu: false });
    assert!(look(&fake, &Verdicts::default()).calibrates);
    // Little free memory may pass, a slow processor does not.
    fake.ram = 0;
    let local = look(&fake, &Verdicts::default());
    assert!(local.unavailable && local.passing);
    fake.ram = 8 * GIB;
    let slow = Verdicts {
        saved: Some(CpuCheck {
            cpu: "Test CPU".into(),
            model: crate::speech::TranslationModel::Light.id().into(),
            secs: 90.0,
            limit: 20.0,
        }),
        session: None,
    };
    let local = look(&fake, &slow);
    assert!(local.unavailable && !local.calibrates && !local.passing);
}
