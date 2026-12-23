use super::*;
use lanterna_core::speech::model_policy::{GIB, Gpu, Plan, choose_translation};

fn cap(gpu: Gpu, vram: u64, cpu: CpuState) -> Capacity {
    Capacity { gpu, vram, cpu }
}

#[test]
fn windows_lets_the_light_model_fall_back_to_the_processor_and_never_the_7b() {
    let small = cap(Gpu::None, 0, CpuState::Passed);
    assert_eq!(
        availability(TranslationModel::Light, &small),
        Ok(Placement::Cpu)
    );
    assert_eq!(
        availability(TranslationModel::Accurate, &small),
        Err(Why::NeedsGpu { gib_needed: 7.5 })
    );
    assert_eq!(
        choose_translation(TranslationChoice::Auto, &small, POLICY),
        Some(Plan {
            model: TranslationModel::Light,
            placement: Placement::Cpu
        })
    );
    let big = cap(Gpu::Discrete, 10 * GIB, CpuState::Untested);
    assert_eq!(
        choose_translation(TranslationChoice::Auto, &big, POLICY),
        Some(Plan {
            model: TranslationModel::Accurate,
            placement: Placement::Gpu
        })
    );
    assert_eq!(
        effective_choice(TranslationChoice::Accurate, &small),
        TranslationChoice::Auto
    );
}
