use crate::platform::traits::{
    CapturedFrame, OcrEngine as OcrEngineTrait, OcrOutput, PixelOrder, swap_rb_channels_in_place,
};
use std::sync::Mutex;
use std::time::Instant;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Security::Cryptography::CryptographicBuffer;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::HSTRING;

/// One `OcrEngine` for the whole process. Creating it reads the user's language profile, which
/// cost time on every capture. The engine is agile (`Send + Sync`). The lock also keeps two
/// recognitions from running on it at the same time.
static ENGINE: Mutex<Option<OcrEngine>> = Mutex::new(None);

fn create_engine() -> Result<OcrEngine, String> {
    OcrEngine::TryCreateFromUserProfileLanguages()
        .or_else(|_| {
            let lang = Language::CreateLanguage(&HSTRING::from("en-US"))?;
            OcrEngine::TryCreateFromLanguage(&lang)
        })
        .map_err(|e| format!("failed creating Windows OcrEngine: {e}"))
}

/// Zero-dependency local Windows 10/11 OCR fast-path (`Windows.Media.Ocr`).
#[derive(Default)]
pub struct WindowsOcrEngine;

impl OcrEngineTrait for WindowsOcrEngine {
    fn extract_text(&self, frame: &CapturedFrame) -> Result<OcrOutput, String> {
        let started = Instant::now();
        if frame.width == 0 || frame.height == 0 || frame.pixels.is_empty() {
            return Err("empty image frame passed to OCR".to_string());
        }

        // Initialize COM MTA on worker thread if not already initialized.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };

        // SoftwareBitmap wants BGRA8. Screen grabs already are; decoded files are RGBA.
        let (ibuffer, alpha_mode) = match frame.order {
            PixelOrder::Bgra => (
                CryptographicBuffer::CreateFromByteArray(&frame.pixels),
                // GetDIBits leaves the fourth byte at 0, so it must not be read as alpha.
                BitmapAlphaMode::Ignore,
            ),
            PixelOrder::Rgba => {
                let mut bgra = frame.pixels.clone();
                swap_rb_channels_in_place(&mut bgra);
                (
                    CryptographicBuffer::CreateFromByteArray(&bgra),
                    BitmapAlphaMode::Premultiplied,
                )
            }
        };
        let ibuffer = ibuffer.map_err(|e| format!("CryptographicBuffer failed: {e}"))?;
        let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
            &ibuffer,
            BitmapPixelFormat::Bgra8,
            frame.width as i32,
            frame.height as i32,
            alpha_mode,
        )
        .map_err(|e| format!("SoftwareBitmap creation failed: {e}"))?;

        let mut slot = ENGINE
            .lock()
            .map_err(|_| "OCR engine lock poisoned".to_string())?;
        if slot.is_none() {
            *slot = Some(create_engine()?);
        }
        let engine = slot.as_ref().expect("engine was just set");

        let async_op = engine
            .RecognizeAsync(&bitmap)
            .map_err(|e| format!("RecognizeAsync start failed: {e}"))?;
        let ocr_result = async_op
            .join()
            .map_err(|e| format!("RecognizeAsync execution failed: {e}"))?;
        drop(slot);
        let lines = ocr_result
            .Lines()
            .map_err(|e| format!("failed reading OCR lines: {e}"))?;

        let mut collected = Vec::new();
        for line in &lines {
            if let Ok(text) = line.Text() {
                let s = text.to_string_lossy();
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    collected.push(trimmed.to_string());
                }
            }
        }

        let line_count = collected.len();
        Ok(OcrOutput {
            text: collected.join("\n"),
            elapsed_ms: started.elapsed().as_millis() as u64,
            line_count,
        })
    }
}
