use bytemuck::{Pod, Zeroable};
use fdsm;
use fdsm::bezier::scanline::FillRule;
use fdsm::generate::generate_msdf;
use fdsm::render::correct_sign_msdf;
use fdsm::shape::Shape;
use fdsm::transform::Transform;
use image::{ImageReader, RgbImage};
use nalgebra::{Affine2, Similarity2, Vector2};
use std::path::Path;
use ttf_parser;
use ttf_parser::{Face, Rect};

const ASCII_CHARS: &str = "!\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~";
const ASCII_COUNT: usize = 95;
const SDF_RANGE: f64 = 4.0;
const SDF_SHRINKAGE: f64 = 16.0;

pub struct VxFont {
    pub atlas: RgbImage,
    pub meta: VxFontMeta,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct VxFontMeta {
    pub hor_advance: u32,
    pub ascii_u: [u32; ASCII_COUNT + 1], // + 1 is padding for alignment
}

impl VxFontMeta {
    fn new() -> Self {
        VxFontMeta {
            hor_advance: 0,
            ascii_u: [0; ASCII_COUNT + 1],
        }
    }
}

fn shape_transformation(bounding_box: &Rect) -> Affine2<f64> {
    nalgebra::convert::<_, Affine2<f64>>(Similarity2::new(
        Vector2::new(
            SDF_RANGE - bounding_box.x_min as f64 / SDF_SHRINKAGE,
            SDF_RANGE - bounding_box.y_min as f64 / SDF_SHRINKAGE,
        ),
        0.0,
        1.0 / SDF_SHRINKAGE,
    ))
}

fn glyph_dim(bounding_box: &Rect) -> (u32, u32) {
    let width = ((bounding_box.x_max as f64 - bounding_box.x_min as f64) / SDF_SHRINKAGE
        + 2.0 * SDF_RANGE)
        .ceil() as u32;
    let height = ((bounding_box.y_max as f64 - bounding_box.y_min as f64) / SDF_SHRINKAGE
        + 2.0 * SDF_RANGE)
        .ceil() as u32;
    (width, height)
}

fn generate_glyph_msdf(face: &Face, ch: char) -> (RgbImage, f64) {
    let glyph_id = face.glyph_index(ch).unwrap();
    let bbox = face.glyph_bounding_box(glyph_id).unwrap();
    let transformation = shape_transformation(&bbox);
    let (w, h) = glyph_dim(&bbox);
    let glyph_top = bbox.y_max as f64 / SDF_SHRINKAGE;

    let mut shape = fdsm_ttf_parser::load_shape_from_face(&face, glyph_id).unwrap();
    shape.transform(&transformation);
    let colored_shape = Shape::edge_coloring_simple(shape, 0.03, 0);
    let prepared_colored_shape = colored_shape.prepare();
    let mut glyph_msdf = RgbImage::new(w, h);
    generate_msdf(&prepared_colored_shape, SDF_RANGE, &mut glyph_msdf);
    correct_sign_msdf(&mut glyph_msdf, &prepared_colored_shape, FillRule::Nonzero);
    (glyph_msdf, glyph_top)
}

pub fn generate_msdf_atlas(font_data: &[u8]) -> VxFont {
    let mut glyph_images = Vec::with_capacity(ASCII_COUNT);
    let face = Face::parse(&font_data, 0).expect("Failed font parsing");
    let dummy_glyph = face.glyph_index('A').unwrap();
    let mut meta = VxFontMeta::new();
    meta.hor_advance = (face.glyph_hor_advance(dummy_glyph).unwrap() as f64 / SDF_SHRINKAGE).ceil() as u32;

    let asc_px = face.ascender() as f64 / SDF_SHRINKAGE;
    let desc_px = face.descender() as f64 / SDF_SHRINKAGE;
    let y_baseline = asc_px + SDF_RANGE;

    let mut atlas_w = 0;
    let atlas_h = (asc_px - desc_px + (2.0 * SDF_RANGE)).ceil() as u32;

    for ch in ASCII_CHARS.chars() {
        let (glyph_msdf, glyph_top) = generate_glyph_msdf(&face, ch);
        let y_offset = (y_baseline - glyph_top) as i64;
        atlas_w += glyph_msdf.width();
        glyph_images.push((glyph_msdf, y_offset));
    }

    let mut atlas = RgbImage::new(atlas_w, atlas_h);
    let mut x_offset = 0;
    let mut atlas_u_index = 1; // skipping ' '

    for (mut glyph, y_offset) in glyph_images {
        image::imageops::flip_vertical_in_place(&mut glyph);
        image::imageops::overlay(&mut atlas, &glyph, x_offset as i64, y_offset);
        meta.ascii_u[atlas_u_index] = x_offset;
        atlas_u_index += 1;
        x_offset += glyph.width();
    }
    meta.ascii_u[atlas_u_index] = x_offset;

    VxFont {
        atlas,
        meta,
    }
}

pub fn read_font_atlas(filename: &str) -> VxFont {
    let mut meta_path = Path::new(filename).to_path_buf();
    meta_path.set_extension("msdf_meta");
    let meta_filename = meta_path.to_str().unwrap();
    let meta_file = std::fs::read(meta_filename).unwrap();
    let meta_data: VxFontMeta = *bytemuck::from_bytes(&meta_file);

    let atlas_image = ImageReader::open(filename)
        .unwrap()
        .decode()
        .unwrap()
        .into_rgb8();
    VxFont {
        atlas: atlas_image,
        meta: meta_data,
    }
}

pub fn write_font_atlas(filename: &str, vx_font: &VxFont) {
    let mut meta_path = Path::new(filename).to_path_buf();
    meta_path.set_extension("msdf_meta");
    std::fs::write(meta_path, bytemuck::bytes_of(&vx_font.meta)).unwrap();
    vx_font.atlas.save(filename).unwrap();
}

// pub fn main() {
//     let font_data = std::fs::read("JetBrainsMonoNL-Regular.ttf").expect("Failed font load");
//
//     let vx_font = generate_msdf_atlas(&font_data);
//     write_font_atlas("saved_font_atlas.png", &vx_font);
//
//     // let vx_font = read_font_atlas("saved_font_atlas.png");
//     save_msdf_render(&vx_font.atlas, "saved_font_atlas_preview.png");
//     println!("{:?}", vx_font.meta);
// }
//
// fn save_msdf_render(msdf_image: &RgbImage, filename: &str) {
//     let mut preview = GrayImage::new(msdf_image.width() * 10, msdf_image.height() * 10);
//     render_msdf(msdf_image, &mut preview, SDF_RANGE);
//     preview.save(filename).unwrap();
// }