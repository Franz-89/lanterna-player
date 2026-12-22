use super::*;

#[test]
fn small_reports_add_up_to_whole_steps() {
    let mut wheel = WheelSteps::new(120.0);
    let steps: Vec<i32> = [120.0, 40.0, 40.0, 40.0, 300.0, -120.0]
        .into_iter()
        .map(|delta| wheel.push(delta))
        .collect();
    assert_eq!(steps, [1, 0, 0, 1, 2, -1]);
    // A free-spinning wheel that reports single units loses none.
    let mut wheel = WheelSteps::new(120.0);
    assert_eq!((0..1200).map(|_| wheel.push(1.0)).sum::<i32>(), 10);
}

#[test]
fn turning_back_or_stopping_drops_what_was_left_over() {
    let mut wheel = WheelSteps::new(1.0);
    assert_eq!(wheel.push(0.9), 0);
    assert_eq!(wheel.push(-0.5), 0);
    assert_eq!(wheel.push(-0.5), -1);
    assert_eq!(wheel.push(0.9), 0);
    wheel.reset();
    assert_eq!(wheel.push(0.9), 0);
    assert_eq!((wheel.push(0.0), wheel.push(f64::NAN)), (0, 0));
}
