//! Temperature and tint as gains in linear light, and the way back.

/// Stops of red up (and blue down) at full temperature.
const TEMPERATURE_STOPS: f32 = 0.4;
/// Stops of green down (red and blue up by half as much) at full tint.
const TINT_STOPS: f32 = 0.2;

/// The gains of red, green and blue for temperature, tint and exposure (in stops). The white
/// part has a mean of zero in stops, so it moves colour and not brightness.
pub(super) fn gains(temperature: f32, tint: f32, exposure: f32) -> [f32; 3] {
    let warm = TEMPERATURE_STOPS * temperature;
    let magenta = TINT_STOPS * tint;
    [
        (warm + magenta / 2.0 + exposure).exp2(),
        (-magenta + exposure).exp2(),
        (-warm + magenta / 2.0 + exposure).exp2(),
    ]
}

/// The temperature and tint whose gains turn colour `mean` (linear light) into a neutral one;
/// each is held to `-limit..=limit`.
pub(super) fn neutralising(mean: [f32; 3], limit: f32) -> (f32, f32) {
    let log: Vec<f32> = mean.iter().map(|m| -m.max(1e-3).log2()).collect();
    let average = log.iter().sum::<f32>() / 3.0;
    let (r, g, b) = (log[0] - average, log[1] - average, log[2] - average);
    let temperature = (r - b) / (2.0 * TEMPERATURE_STOPS);
    let tint = -g / TINT_STOPS;
    (temperature.clamp(-limit, limit), tint.clamp(-limit, limit))
}
