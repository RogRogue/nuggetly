use std::env;
use std::fs;
use std::path::PathBuf;

include!("src/icon_art.rs");

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/icon_art.rs");
    println!("cargo:rerun-if-changed=assets/icon_128.bgra");

    let sizes: [usize; 5] = [16, 32, 48, 64, 128];
    let icons: Vec<(u8, Vec<u8>)> = sizes
        .iter()
        .map(|&s| (s as u8, build_icon_dib(s)))
        .collect();

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR missing"));
    let obj_path = out_dir.join("app_icon.o");
    let coff = build_rsrc_coff(&icons);
    fs::write(&obj_path, coff).expect("failed to write app_icon.o");
    println!("cargo:rustc-link-arg={}", obj_path.display());
}

/// Builds a minimal x86_64 COFF object file containing a single `.rsrc` section
/// with multi-size RT_ICON (3, ids=1..N) and RT_GROUP_ICON (14, id=1) so no external
/// rc/windres toolchain is required.
fn build_rsrc_coff(icons: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let count = icons.len();
    assert!(count > 0);

    // GRPICONDIR (6 bytes) + count * GRPICONDIRENTRY (14 bytes)
    let mut grp = Vec::with_capacity(6 + count * 14);
    grp.extend_from_slice(&0u16.to_le_bytes()); // idReserved
    grp.extend_from_slice(&1u16.to_le_bytes()); // idType = 1 (icon)
    grp.extend_from_slice(&(count as u16).to_le_bytes()); // idCount
    for (i, (dim, dib)) in icons.iter().enumerate() {
        grp.push(*dim);
        grp.push(*dim);
        grp.push(0); // bColorCount
        grp.push(0); // bReserved
        grp.extend_from_slice(&1u16.to_le_bytes()); // wPlanes
        grp.extend_from_slice(&32u16.to_le_bytes()); // wBitCount
        grp.extend_from_slice(&(dib.len() as u32).to_le_bytes()); // dwBytesInRes
        grp.extend_from_slice(&((i + 1) as u16).to_le_bytes()); // nID = 1..=count
    }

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

    // Directory layout:
    // root_dir: 16 + 2*8 = 32
    // type3_dir: 16 + count*8
    // type14_dir: 16 + 1*8 = 24
    // lang_icon_dirs: count * (16 + 8) = count * 24
    // lang_grp_dir: 16 + 8 = 24
    // data_entries_icon: count * 16
    // data_entry_grp: 16
    let type3_off = 32u32;
    let type3_size = 16 + (count as u32) * 8;
    let type14_off = type3_off + type3_size;
    let type14_size = 24u32;
    let lang_icon_base = type14_off + type14_size;
    let lang_grp_off = lang_icon_base + (count as u32) * 24;
    let data_icon_base = lang_grp_off + 24;
    let data_grp_off = data_icon_base + (count as u32) * 16;
    let payload_off = data_grp_off + 16;

    const SUBDIR: u32 = 0x8000_0000;
    let mut rsrc = Vec::new();

    // Root directory (RT_ICON=3, RT_GROUP_ICON=14)
    push_dir(&mut rsrc, 2);
    push_entry(&mut rsrc, 3, SUBDIR | type3_off);
    push_entry(&mut rsrc, 14, SUBDIR | type14_off);

    // RT_ICON directory -> ids 1..=count
    push_dir(&mut rsrc, count as u16);
    for i in 0..count {
        push_entry(
            &mut rsrc,
            (i + 1) as u32,
            SUBDIR | (lang_icon_base + (i as u32) * 24),
        );
    }

    // RT_GROUP_ICON directory -> id 1
    push_dir(&mut rsrc, 1);
    push_entry(&mut rsrc, 1, SUBDIR | lang_grp_off);

    // Language dirs for each RT_ICON (0x0409)
    for i in 0..count {
        push_dir(&mut rsrc, 1);
        push_entry(&mut rsrc, 0x0409, data_icon_base + (i as u32) * 16);
    }

    // Language dir for RT_GROUP_ICON (0x0409)
    push_dir(&mut rsrc, 1);
    push_entry(&mut rsrc, 0x0409, data_grp_off);

    // Compute payload offsets
    let mut cur_off = payload_off;
    let mut icon_offsets = Vec::with_capacity(count);
    for (_, dib) in icons {
        icon_offsets.push(cur_off);
        cur_off += ((dib.len() + 3) & !3) as u32;
    }
    let grp_off = cur_off;

    // Data entries (relocation targets: OffsetToData field of each IMAGE_RESOURCE_DATA_ENTRY)
    let mut reloc_vas = Vec::with_capacity(count + 1);
    for (i, (_, dib)) in icons.iter().enumerate() {
        reloc_vas.push(rsrc.len() as u32);
        rsrc.extend_from_slice(&icon_offsets[i].to_le_bytes());
        rsrc.extend_from_slice(&(dib.len() as u32).to_le_bytes());
        rsrc.extend_from_slice(&0u32.to_le_bytes());
        rsrc.extend_from_slice(&0u32.to_le_bytes());
    }
    reloc_vas.push(rsrc.len() as u32);
    rsrc.extend_from_slice(&grp_off.to_le_bytes());
    rsrc.extend_from_slice(&(grp.len() as u32).to_le_bytes());
    rsrc.extend_from_slice(&0u32.to_le_bytes());
    rsrc.extend_from_slice(&0u32.to_le_bytes());

    assert_eq!(rsrc.len() as u32, payload_off);

    // Append icon DIB payloads
    for (_, dib) in icons {
        rsrc.extend_from_slice(dib);
        while rsrc.len() % 4 != 0 {
            rsrc.push(0);
        }
    }
    // Append GRPICONDIR payload
    rsrc.extend_from_slice(&grp);
    while rsrc.len() % 4 != 0 {
        rsrc.push(0);
    }

    let num_relocs = reloc_vas.len();
    let raw_off = 20u32 + 40u32;
    let reloc_off = raw_off + rsrc.len() as u32;
    let sym_off = reloc_off + (num_relocs as u32) * 10;

    let mut obj = Vec::with_capacity(sym_off as usize + 18 + 4);

    // IMAGE_FILE_HEADER
    obj.extend_from_slice(&0x8664u16.to_le_bytes()); // AMD64
    obj.extend_from_slice(&1u16.to_le_bytes()); // NumberOfSections
    obj.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
    obj.extend_from_slice(&sym_off.to_le_bytes()); // PointerToSymbolTable
    obj.extend_from_slice(&1u32.to_le_bytes()); // NumberOfSymbols
    obj.extend_from_slice(&0u16.to_le_bytes()); // SizeOfOptionalHeader
    obj.extend_from_slice(&0u16.to_le_bytes()); // Characteristics

    // IMAGE_SECTION_HEADER (.rsrc)
    obj.extend_from_slice(b".rsrc\0\0\0");
    obj.extend_from_slice(&0u32.to_le_bytes());
    obj.extend_from_slice(&0u32.to_le_bytes());
    obj.extend_from_slice(&(rsrc.len() as u32).to_le_bytes());
    obj.extend_from_slice(&raw_off.to_le_bytes());
    obj.extend_from_slice(&reloc_off.to_le_bytes());
    obj.extend_from_slice(&0u32.to_le_bytes());
    obj.extend_from_slice(&(num_relocs as u16).to_le_bytes());
    obj.extend_from_slice(&0u16.to_le_bytes());
    obj.extend_from_slice(&0x4000_0040u32.to_le_bytes()); // CNT_INITIALIZED_DATA | MEM_READ

    // Section raw data
    obj.extend_from_slice(&rsrc);

    // IMAGE_RELOCATION entries (IMAGE_REL_AMD64_ADDR32NB = 3)
    for va in reloc_vas {
        obj.extend_from_slice(&va.to_le_bytes());
        obj.extend_from_slice(&0u32.to_le_bytes());
        obj.extend_from_slice(&3u16.to_le_bytes());
    }

    // IMAGE_SYMBOL (section symbol for .rsrc)
    obj.extend_from_slice(b".rsrc\0\0\0");
    obj.extend_from_slice(&0u32.to_le_bytes());
    obj.extend_from_slice(&1i16.to_le_bytes());
    obj.extend_from_slice(&0u16.to_le_bytes());
    obj.push(3); // IMAGE_SYM_CLASS_STATIC
    obj.push(0);

    // Empty string table
    obj.extend_from_slice(&4u32.to_le_bytes());
    obj
}
