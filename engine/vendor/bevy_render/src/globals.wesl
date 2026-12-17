struct Globals {
    /// The time since startup in seconds
    /// Wraps to 0 after 1 hour.
    time: f32,
    /// The delta time since the previous frame in seconds
    delta_time: f32,
    /// Frame count since the start of the app.
    /// It wraps to zero when it reaches the maximum value of a u32.
    frame_count: u32,
    // NVForever: the wind (globals.rs NvfWind). Direction and strength now and the frame before,
    // the gusts' displacement (xy now, zw before), and x Advanced weather on, y thunderstorm,
    // z x the frame before.
    nvf_wind: vec4<f32>,
    nvf_previous_wind: vec4<f32>,
    nvf_drift: vec4<f32>,
    nvf_weather: vec4<f32>,
    @if(SIXTEEN_BYTE_ALIGNMENT)
    // WebGL2 structs must be 16 byte aligned.
    _webgl2_padding: f32
};
