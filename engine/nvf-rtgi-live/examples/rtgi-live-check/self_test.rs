//! The kernels' self-test (#8761, `nvf_rtgi_live::self_test`) on this device: each kernel the renderer makes (Moments,
//! Reach, and Texture where live updates can write) passes it, as first made and as compiled again for one that failed
//! it (`Kernel::recompiled`: no pipeline cache, no zeroing of workgroup memory). A FAIL here is a self-test that would
//! refuse a healthy kernel, or a second compile that does not trace.

use super::gpu::Gpu;
use nvf_rtgi_live::{self_test, Kernel, Poll, SelfTest, Target};
use std::sync::Arc;

pub fn run(gpu: &Gpu) -> Result<bool, String> {
    let mut targets = vec![Target::Moments, Target::Reach];
    if gpu.writes.is_ok() {
        targets.push(Target::Texture);
    }
    let mut passed = true;
    for target in targets {
        let kernels = [("made", Kernel::new(&gpu.device, target)?), ("compiled again", Kernel::recompiled(&gpu.device, target)?)];
        for (how, kernel) in kernels {
            let answer = self_test(&gpu.device, &gpu.queue, &Arc::new(kernel), Poll::Wait, &|| ());
            let ok = matches!(answer, SelfTest::Passed(_));
            println!("{} self-test, the {target:?} kernel {how}: {answer:?}", if ok { "PASS" } else { "FAIL" });
            passed &= ok;
        }
    }
    gpu.sound()?;
    Ok(passed)
}
