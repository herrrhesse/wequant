//! A reader of the .npy files numpy writes, for the float64 grids of the fixtures and the benchmark.

use std::path::Path;

use ndarray::{Array2, ShapeBuilder};

/// A little-endian float64 .npy file of two dimensions, in either order.
pub fn read_npy(path: &Path) -> Array2<f64> {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert_eq!(&bytes[..6], b"\x93NUMPY", "{}: not .npy", path.display());
    let (length, start) = match bytes[6] {
        1 => (u16::from_le_bytes([bytes[8], bytes[9]]) as usize, 10),
        _ => (
            u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize,
            12,
        ),
    };
    let header = std::str::from_utf8(&bytes[start..start + length]).expect("ASCII header");
    assert!(
        header.contains("'descr': '<f8'"),
        "{}: not little-endian float64: {header}",
        path.display()
    );
    let fortran = header.contains("'fortran_order': True");
    let shape = header
        .split("'shape': (")
        .nth(1)
        .and_then(|s| s.split(')').next())
        .expect("shape");
    let dims: Vec<usize> = shape
        .split(',')
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim().parse().unwrap())
        .collect();
    assert_eq!(dims.len(), 2, "{}: {dims:?} is not two-dimensional", path.display());
    let data: Vec<f64> = bytes[start + length..]
        .as_chunks::<8>()
        .0
        .iter()
        .map(|c| f64::from_le_bytes(*c))
        .collect();
    Array2::from_shape_vec((dims[0], dims[1]).set_f(fortran), data).expect("shape fits the data")
}
