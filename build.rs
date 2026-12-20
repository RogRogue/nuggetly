use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR missing"));
    let obj_path = out_dir.join("app_icon.o");
    let icon_dib = create_icon_dib_48();
    let coff = build_rsrc_coff(&icon_dib, 48, 48);
    fs::write(&obj_path, coff).expect("failed to write app_icon.o");
    println!("cargo:rustc-link-arg={}", obj_path.display());
}

fn create_icon_dib_48() -> Vec<u8> {
    const SIZE: usize = 48;
    const HEADER: usize = 40;
    const COLOR_BYTES: usize = SIZE * SIZE * 4;
    // 1bpp AND mask: each row is padded to 4-byte boundary -> 48 bits = 6 bytes -> 8 bytes/row
    const MASK_STRIDE: usize = ((SIZE + 31) / 32) * 4;
    const MASK_BYTES: usize = MASK_STRIDE * SIZE;

    let mut dib = vec![0u8; HEADER + COLOR_BYTES + MASK_BYTES];
    // BITMAPINFOHEADER
    dib[0..4].copy_from_slice(&(HEADER as u32).to_le_bytes());
    dib[4..8].copy_from_slice(&(SIZE as i32).to_le_bytes());
    dib[8..12].copy_from_slice(&((SIZE * 2) as i32).to_le_bytes()); // color + mask height
    dib[12..14].copy_from_slice(&(1u16).to_le_bytes()); // biPlanes
    dib[14..16].copy_from_slice(&(32u16).to_le_bytes()); // biBitCount
    dib[20..24].copy_from_slice(&((COLOR_BYTES + MASK_BYTES) as u32).to_le_bytes());

    let cx = 23.5_f64;
    let cy = 23.5_f64;
    let outer_r = 21.0_f64;

    for y in 0..SIZE {
        for x in 0..SIZE {
            let dx = x as f64 - cx;
            let dy = y as f64 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            let alpha = (outer_r + 0.8 - dist).clamp(0.0, 1.0);
            if alpha <= 0.001 {
                // Transparent pixel -> set AND mask bit to 1
                let row = (SIZE - 1) - y;
                let mask_idx = HEADER + COLOR_BYTES + row * MASK_STRIDE + (x / 8);
                dib[mask_idx] |= 0x80 >> (x % 8);
                continue;
            }

            let mut r = 29.0;
            let mut g = 185.0;
            let mut b = 84.0;

            let wave = wave_intensity(x as f64, y as f64, cx, 35.0, 18.6, 1.9, 11.4)
                .max(wave_intensity(x as f64, y as f64, cx, 37.2, 14.6, 1.7, 9.3))
                .max(wave_intensity(x as f64, y as f64, cx, 39.4, 10.7, 1.5, 7.2));
            if wave > 0.0 {
                r = r * (1.0 - wave) + 18.0 * wave;
                g = g * (1.0 - wave) + 18.0 * wave;
                b = b * (1.0 - wave) + 18.0 * wave;
            }

            let row = (SIZE - 1) - y;
            let idx = HEADER + (row * SIZE + x) * 4;
            dib[idx] = b.round().clamp(0.0, 255.0) as u8;
            dib[idx + 1] = g.round().clamp(0.0, 255.0) as u8;
            dib[idx + 2] = r.round().clamp(0.0, 255.0) as u8;
            dib[idx + 3] = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }

    dib
}

fn wave_intensity(
    x: f64,
    y: f64,
    acx: f64,
    acy: f64,
    radius: f64,
    half_w: f64,
    half_span: f64,
) -> f64 {
    if (x - acx).abs() > half_span || y >= acy {
        return 0.0;
    }
    let dx = x - acx;
    let dy = y - acy;
    let d = ((dx * dx + dy * dy).sqrt() - radius).abs();
    let edge = ((half_span - (x - acx).abs()) / 1.8).clamp(0.0, 1.0);
    ((half_w + 0.65 - d) / 1.3).clamp(0.0, 1.0) * edge
}

/// Builds a minimal x86_64 COFF object file containing a single `.rsrc` section
/// with RT_ICON (3, id=1) and RT_GROUP_ICON (14, id=1) so no external rc/windres is needed.
fn build_rsrc_coff(icon_dib: &[u8], width: u8, height: u8) -> Vec<u8> {
    // Build GRPICONDIR (6 bytes) + GRPICONDIRENTRY (14 bytes) = 20 bytes
    let mut grp = Vec::with_capacity(20);
    grp.extend_from_slice(&0u16.to_le_bytes()); // idReserved
    grp.extend_from_slice(&1u16.to_le_bytes()); // idType = 1 (icon)
    grp.extend_from_slice(&1u16.to_le_bytes()); // idCount = 1
    grp.push(width);
    grp.push(height);
    grp.push(0); // bColorCount
    grp.push(0); // bReserved
    grp.extend_from_slice(&1u16.to_le_bytes()); // wPlanes
    grp.extend_from_slice(&32u16.to_le_bytes()); // wBitCount
    grp.extend_from_slice(&(icon_dib.len() as u32).to_le_bytes()); // dwBytesInRes
    grp.extend_from_slice(&1u16.to_le_bytes()); // nID = 1

    // Resource directory tree layout (all offsets relative to start of .rsrc):
    // 0x00: Root dir (16) + 2 entries (16) = 32 bytes (types 3 and 14)
    // 0x20: Type 3 dir (16) + 1 entry (8) = 24 bytes (id 1)
    // 0x38: Type 14 dir (16) + 1 entry (8) = 24 bytes (id 1)
    // 0x50: Lang dir for RT_ICON id 1 (16) + 1 entry (8) = 24 bytes (lang 0x0409)
    // 0x68: Lang dir for RT_GROUP_ICON id 1 (16) + 1 entry (8) = 24 bytes (lang 0x0409)
    // 0x80: DataEntry for RT_ICON (16 bytes) -> reloc at 0x80
    // 0x90: DataEntry for RT_GROUP_ICON (16 bytes) -> reloc at 0x90
    // 0xA0: icon_dib bytes (aligned to 4)
    // 0xA0 + icon_padded: grp bytes (20 bytes)
    let mut rsrc = Vec::new();

    // Helper closures to push dir header & entries
    let push_dir = |buf: &mut Vec<u8>, id_entries: u16| {
        buf.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
        buf.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
        buf.extend_from_slice(&0u16.to_le_bytes()); // MajorVersion
        buf.extend_from_slice(&0u16.to_le_bytes()); // MinorVersion
        buf.extend_from_slice(&0u16.to_le_bytes()); // NumberOfNamedEntries
        buf.extend_from_slice(&id_entries.to_le_bytes());
    };
    let push_entry = |buf: &mut Vec<u8>, id: u32, offset_or_data: u32| {
        buf.extend_from_slice(&id.to_le_bytes());
        buf.extend_from_slice(&offset_or_data.to_le_bytes());
    };

    const SUBDIR: u32 = 0x8000_0000;
    // 0x00: Root directory
    push_dir(&mut rsrc, 2);
    push_entry(&mut rsrc, 3, SUBDIR | 0x20); // RT_ICON
    push_entry(&mut rsrc, 14, SUBDIR | 0x38); // RT_GROUP_ICON

    // 0x20: RT_ICON -> id 1
    push_dir(&mut rsrc, 1);
    push_entry(&mut rsrc, 1, SUBDIR | 0x50);

    // 0x38: RT_GROUP_ICON -> id 1
    push_dir(&mut rsrc, 1);
    push_entry(&mut rsrc, 1, SUBDIR | 0x68);

    // 0x50: RT_ICON id 1 -> lang 0x0409 -> DataEntry 0x80
    push_dir(&mut rsrc, 1);
    push_entry(&mut rsrc, 0x0409, 0x80);

    // 0x68: RT_GROUP_ICON id 1 -> lang 0x0409 -> DataEntry 0x90
    push_dir(&mut rsrc, 1);
    push_entry(&mut rsrc, 0x0409, 0x90);

    let icon_data_off = 0xA0u32;
    let icon_padded_len = (icon_dib.len() + 3) & !3;
    let grp_data_off = icon_data_off + icon_padded_len as u32;

    // 0x80: DataEntry for RT_ICON
    rsrc.extend_from_slice(&icon_data_off.to_le_bytes());
    rsrc.extend_from_slice(&(icon_dib.len() as u32).to_le_bytes());
    rsrc.extend_from_slice(&0u32.to_le_bytes()); // CodePage
    rsrc.extend_from_slice(&0u32.to_le_bytes()); // Reserved

    // 0x90: DataEntry for RT_GROUP_ICON
    rsrc.extend_from_slice(&grp_data_off.to_le_bytes());
    rsrc.extend_from_slice(&(grp.len() as u32).to_le_bytes());
    rsrc.extend_from_slice(&0u32.to_le_bytes());
    rsrc.extend_from_slice(&0u32.to_le_bytes());

    assert_eq!(rsrc.len(), 0xA0);
    rsrc.extend_from_slice(icon_dib);
    while rsrc.len() % 4 != 0 {
        rsrc.push(0);
    }
    rsrc.extend_from_slice(&grp);
    while rsrc.len() % 4 != 0 {
        rsrc.push(0);
    }

    // Build x86_64 COFF file:
    // Header: 20 bytes
    // Section header (.rsrc): 40 bytes
    // Raw data (.rsrc): rsrc.len() bytes
    // Relocations: 2 * 10 = 20 bytes
    // Symbol table: 1 * 18 = 18 bytes
    // String table: 4 bytes (just size = 4)
    let raw_off = 20u32 + 40u32;
    let reloc_off = raw_off + rsrc.len() as u32;
    let sym_off = reloc_off + 20u32;

    let mut obj = Vec::with_capacity(sym_off as usize + 18 + 4);

    // IMAGE_FILE_HEADER
    obj.extend_from_slice(&0x8664u16.to_le_bytes()); // Machine = IMAGE_FILE_MACHINE_AMD64
    obj.extend_from_slice(&1u16.to_le_bytes()); // NumberOfSections = 1
    obj.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
    obj.extend_from_slice(&sym_off.to_le_bytes()); // PointerToSymbolTable
    obj.extend_from_slice(&1u32.to_le_bytes()); // NumberOfSymbols = 1
    obj.extend_from_slice(&0u16.to_le_bytes()); // SizeOfOptionalHeader
    obj.extend_from_slice(&0u16.to_le_bytes()); // Characteristics

    // IMAGE_SECTION_HEADER (.rsrc)
    obj.extend_from_slice(b".rsrc\0\0\0");
    obj.extend_from_slice(&0u32.to_le_bytes()); // VirtualSize
    obj.extend_from_slice(&0u32.to_le_bytes()); // VirtualAddress
    obj.extend_from_slice(&(rsrc.len() as u32).to_le_bytes()); // SizeOfRawData
    obj.extend_from_slice(&raw_off.to_le_bytes()); // PointerToRawData
    obj.extend_from_slice(&reloc_off.to_le_bytes()); // PointerToRelocations
    obj.extend_from_slice(&0u32.to_le_bytes()); // PointerToLinenumbers
    obj.extend_from_slice(&2u16.to_le_bytes()); // NumberOfRelocations
    obj.extend_from_slice(&0u16.to_le_bytes()); // NumberOfLinenumbers
    // IMAGE_SCN_CNT_INITIALIZED_DATA | IMAGE_SCN_MEM_READ
    obj.extend_from_slice(&0x4000_0040u32.to_le_bytes());

    // Section raw data
    obj.extend_from_slice(&rsrc);

    // IMAGE_RELOCATION x2 (IMAGE_REL_AMD64_ADDR32NB = 3)
    obj.extend_from_slice(&0x80u32.to_le_bytes()); // VirtualAddress (OffsetToData of RT_ICON)
    obj.extend_from_slice(&0u32.to_le_bytes()); // SymbolTableIndex = 0 (.rsrc)
    obj.extend_from_slice(&3u16.to_le_bytes()); // Type = IMAGE_REL_AMD64_ADDR32NB

    obj.extend_from_slice(&0x90u32.to_le_bytes()); // VirtualAddress (OffsetToData of RT_GROUP_ICON)
    obj.extend_from_slice(&0u32.to_le_bytes()); // SymbolTableIndex = 0 (.rsrc)
    obj.extend_from_slice(&3u16.to_le_bytes()); // Type = IMAGE_REL_AMD64_ADDR32NB

    // IMAGE_SYMBOL (section symbol for .rsrc)
    obj.extend_from_slice(b".rsrc\0\0\0");
    obj.extend_from_slice(&0u32.to_le_bytes()); // Value
    obj.extend_from_slice(&1i16.to_le_bytes()); // SectionNumber = 1
    obj.extend_from_slice(&0u16.to_le_bytes()); // Type
    obj.push(3); // StorageClass = IMAGE_SYM_CLASS_STATIC
    obj.push(0); // NumberOfAuxSymbols

    // Empty string table (4 bytes)
    obj.extend_from_slice(&4u32.to_le_bytes());

    obj
}
