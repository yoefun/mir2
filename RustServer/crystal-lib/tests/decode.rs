use crystal_lib::{Frame, LibError, LibFile, MaskMeta};
use flate2::{write::GzEncoder, Compression};
use std::io::Write;
use tempfile::NamedTempFile;

fn zip(bytes: &[u8]) -> Vec<u8> {
    let mut z = GzEncoder::new(Vec::new(), Compression::fast());
    z.write_all(bytes).unwrap();
    z.finish().unwrap()
}

fn specimen() -> Vec<u8> {
    let mut data = vec![0; 20];
    for (n, v) in [3i32, 2, 0, 20, 0].iter().enumerate() {
        data[4 * n..4 * n + 4].copy_from_slice(&v.to_le_bytes());
    }
    for v in [2i16, 1, -3, 5, 7, -9] {
        data.extend(v.to_le_bytes());
    }
    data.push(128 | 3);
    let base = zip(&[3, 2, 1, 255, 6, 5, 4, 64]);
    data.extend((base.len() as i32).to_le_bytes());
    data.extend(base);
    for v in [1i16, 1, -1, 2] {
        data.extend(v.to_le_bytes());
    }
    let overlay = zip(&[7, 8, 9, 10]);
    data.extend((overlay.len() as i32).to_le_bytes());
    data.extend(overlay);
    let tail = data.len() as i32;
    data[8..12].copy_from_slice(&tail.to_le_bytes());
    data.extend(1i32.to_le_bytes());
    data.push(9);
    for v in [10i32, 4, 2, 110, 0, 0, 0, 0] {
        data.extend(v.to_le_bytes());
    }
    data.extend([1, 0]);
    data
}

fn open(bytes: &[u8]) -> Result<LibFile, LibError> {
    let mut f = NamedTempFile::new().unwrap();
    f.write_all(bytes).unwrap();
    LibFile::load(f.path())
}

#[test]
fn v3_mask_has_own_length_dimensions_and_anchor() {
    let lib = open(&specimen()).unwrap();
    let frame = lib.frame(9).unwrap();
    assert_eq!(frame.index(2, 0), Some(25));
    assert_eq!(frame.index(2, 3), Some(22));
    assert_eq!(frame.index(8, 0), None);
    let image = lib.get_image(0).unwrap();
    assert_eq!((image.width, image.height, image.x, image.y), (2, 1, -3, 5));
    assert_eq!(
        image.mask,
        Some(MaskMeta {
            width: 1,
            height: 1,
            x: -1,
            y: 2
        })
    );
    assert_eq!(image.mask_rgba().unwrap(), [9, 8, 7, 10]);
    assert_eq!(image.into_rgba(), [1, 2, 3, 255, 4, 5, 6, 64]);
    assert!(matches!(lib.get_image(1), Err(LibError::BadOffset)));
    assert!(matches!(lib.get_image(2), Err(LibError::IndexOutOfRange)));
}

#[test]
fn v2_index_reads_safely_from_shared_workers() {
    let mut bytes = specimen();
    bytes[..4].copy_from_slice(&2i32.to_le_bytes());
    bytes[8..12].copy_from_slice(&20i32.to_le_bytes());
    bytes[12..16].fill(0);
    let lib = open(&bytes).unwrap();
    assert!(lib.frame(9).is_none());
    let workers = (0..4)
        .map(|_| {
            let lib = lib.clone();
            std::thread::spawn(move || {
                for _ in 0..30 {
                    assert_eq!(lib.metadata(0).unwrap().shadow_y, -9);
                    assert_eq!(lib.get_image(0).unwrap().pixels_rgba()[0], 1);
                }
            })
        })
        .collect::<Vec<_>>();
    for job in workers {
        job.join().unwrap();
    }
}

#[test]
fn invalid_dimensions_offsets_sizes_and_frame_arithmetic_are_rejected() {
    let mut bytes = specimen();
    assert!(open(&bytes[..9]).is_err());
    bytes[20..22].copy_from_slice(&1i16.to_le_bytes());
    assert!(matches!(
        open(&bytes).unwrap().get_image(0),
        Err(LibError::BadDecompressedSize)
    ));
    bytes[20..22].fill(0);
    assert!(matches!(
        open(&bytes).unwrap().get_image(0),
        Err(LibError::CorruptImageHeader)
    ));
    bytes[8..12].copy_from_slice(&i32::MAX.to_le_bytes());
    assert!(matches!(open(&bytes), Err(LibError::InvalidHeader)));
    let f = Frame {
        start: i32::MAX,
        count: 2,
        skip: 0,
        interval: 1,
        reverse: false,
        blend: false,
    };
    assert_eq!(f.index(1, 0), None);
}
