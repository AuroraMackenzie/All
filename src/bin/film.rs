//! Encode a full-resolution GIF with the system's Image I/O framework and
//! a lossless APNG using the project's existing PNG dependency.
use super::*;
use std::{
    ffi::c_void,
    io::{BufReader, BufWriter},
    ptr,
};
type Handle = *const c_void;
#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    static kCGImagePropertyGIFDictionary: *const Obj;
    static kCGImagePropertyGIFDelayTime: *const Obj;
    static kCGImagePropertyGIFLoopCount: *const Obj;
    fn CGImageSourceCreateWithURL(url: Handle, options: Handle) -> Handle;
    fn CGImageSourceCreateImageAtIndex(source: Handle, index: usize, options: Handle) -> Handle;
    fn CGImageDestinationCreateWithURL(url: Handle, format: Handle, count: usize, options: Handle) -> Handle;
    fn CGImageDestinationSetProperties(dest: Handle, props: Handle);
    fn CGImageDestinationAddImage(dest: Handle, image: Handle, props: Handle);
    fn CGImageDestinationFinalize(dest: Handle) -> bool;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(obj: Handle);
}
unsafe fn url(path: &Path) -> Id {
    obj![class!(NSURL),fileURLWithPath:&*ns(&path.to_string_lossy())]
}
fn cf(v: &Id) -> Handle {
    Retained::as_ptr(v).cast()
}
unsafe fn properties(key: *const Obj, number: Id) -> Id {
    let inner = obj![class!(NSDictionary),dictionaryWithObject:&*number,forKey:&*key];
    obj![class!(NSDictionary),dictionaryWithObject:&*inner,forKey:&*kCGImagePropertyGIFDictionary]
}
pub(super) unsafe fn encode(dir: &Path, frames: &[(PathBuf, u16)]) {
    let output = url(&dir.join("Limit.gif"));
    let kind = ns("com.compuserve.gif");
    let gif = CGImageDestinationCreateWithURL(cf(&output), Retained::as_ptr(&kind).cast(), frames.len(), ptr::null());
    assert!(!gif.is_null());
    let loops = properties(kCGImagePropertyGIFLoopCount, obj![class!(NSNumber),numberWithInt:0i32]);
    CGImageDestinationSetProperties(gif, cf(&loops));
    let target = fs::File::create(dir.join("Limit.apng")).unwrap();
    let mut enc = png::Encoder::new(BufWriter::new(target), 1920, 1080);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_animated(frames.len() as u32, 0).unwrap();
    let mut writer = enc.write_header().unwrap();
    for (path, delay) in frames {
        let src = CGImageSourceCreateWithURL(cf(&url(path)), ptr::null());
        assert!(!src.is_null());
        let image = CGImageSourceCreateImageAtIndex(src, 0, ptr::null());
        assert!(!image.is_null());
        let time = obj![class!(NSNumber), numberWithDouble:*delay as f64/100.0];
        let attrs = properties(kCGImagePropertyGIFDelayTime, time);
        CGImageDestinationAddImage(gif, image, cf(&attrs));
        CFRelease(image);
        CFRelease(src);
        let mut decoder = png::Decoder::new(BufReader::new(fs::File::open(path).unwrap()));
        decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
        let mut reader = decoder.read_info().unwrap();
        let mut bytes = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut bytes).unwrap();
        assert_eq!((info.width, info.height, info.color_type), (1920, 1080, png::ColorType::Rgba));
        writer.set_frame_delay(*delay, 100).unwrap();
        writer.write_image_data(&bytes[..info.buffer_size()]).unwrap();
    }
    writer.finish().unwrap();
    assert!(CGImageDestinationFinalize(gif));
    CFRelease(gif);
    println!("Captured {} complete AppKit frames, 1920 x 1080", frames.len());
}
