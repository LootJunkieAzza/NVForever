//! What the Apple platforms share (docs/design/apple-platforms.md): MetalFX upscaling on the
//! Metal renderer (`apple_metal`: macOS and iPadOS) and the UIKit side of iPad
//! (`uikit`: physical keyboard and mouse through GameController). `build.rs` sets both names.

pub(crate) mod metalfx;
#[cfg(uikit)]
pub(crate) mod ios_input;
