//! Writing .npy files (numpy format 1.0), for handing matrices to the Python comparison (tools/app_export/compare.py).

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use crate::dtype::{DType, Element};
use crate::error::{At, Result};
use crate::read::Matrix;

fn descr(dtype: DType) -> &'static str {
    match dtype {
        DType::I8 => "|i1",
        DType::I16 => "<i2",
        DType::I32 => "<i4",
        DType::I64 => "<i8",
        DType::F64 => "<f8",
        DType::U32 => "<u4",
        DType::S16 => "|S16",
    }
}

/// Write values of the given shape; fortran: the values are column by column.
pub fn write<T: Element>(path: &Path, shape: &[usize], fortran: bool, values: &[T]) -> Result<()> {
    assert_eq!(
        shape.iter().product::<usize>(),
        values.len(),
        "shape {shape:?} for {} values",
        values.len()
    );
    let dims: Vec<String> = shape.iter().map(|d| d.to_string()).collect();
    let shape_text = if dims.len() == 1 {
        format!("({},)", dims[0])
    } else {
        format!("({})", dims.join(", "))
    };
    let order = if fortran { "True" } else { "False" };
    let mut header = format!(
        "{{'descr': '{}', 'fortran_order': {order}, 'shape': {shape_text}, }}",
        descr(T::DTYPE)
    );
    let total = 10 + header.len() + 1;
    header.push_str(&" ".repeat(total.next_multiple_of(64) - total));
    header.push('\n');
    let file = File::create(path).at(path)?;
    let mut out = BufWriter::new(file);
    out.write_all(b"\x93NUMPY\x01\x00").at(path)?;
    out.write_all(&(header.len() as u16).to_le_bytes()).at(path)?;
    out.write_all(header.as_bytes()).at(path)?;
    out.write_all(bytemuck::cast_slice(values)).at(path)?;
    out.flush().at(path)
}

/// A matrix as a (rows, cols) array.
pub fn write_matrix<T: Element + Copy>(path: &Path, matrix: &Matrix<T>) -> Result<()> {
    write(path, &[matrix.rows(), matrix.cols()], true, matrix.data())
}
