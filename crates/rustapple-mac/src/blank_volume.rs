//! Empty file systems for new hard disks (REQ-MAC-026).
//!
//! The format is the hierarchical file system that every Macintosh since the
//! Macintosh Plus can use. A volume begins with two blocks for starting, a
//! description, and a map of the used space. Two sorted trees follow, one for the
//! parts of files in many pieces and one, the catalog, for all names.

/// Bytes in a block.
const BLOCK_BYTES: usize = 512;

/// The block with the description of the volume.
const DESCRIPTION_BLOCK: usize = 2;

/// The first block of the map of the used space.
const MAP_BLOCK: usize = 3;

/// The most units of space that a volume can count.
const MOST_UNITS: usize = 0xFFFF;

/// Bytes of the tree for files in many pieces, and of the catalog. The first
/// node of a tree can count as many nodes as the catalog has here.
const PIECES_BYTES: usize = 512 << 10;
const CATALOG_BYTES: usize = 1 << 20;

/// Sizes in megabytes that make sense for a new hard disk. A larger one would
/// waste space, because every file takes at least one unit.
pub const MEGABYTES: std::ops::RangeInclusive<usize> = 10..=2000;

/// The longest name of a volume.
const LONGEST_NAME: usize = 27;

/// Puts numbers and texts one after the other into a block (REQ-MAC-026).
struct Writer<'a> {
    bytes: &'a mut [u8],
    place: usize,
}

impl Writer<'_> {
    /// Adds bytes (REQ-MAC-026).
    fn put(&mut self, bytes: &[u8]) -> &mut Self {
        self.bytes[self.place..self.place + bytes.len()].copy_from_slice(bytes);
        self.place += bytes.len();
        self
    }

    /// Adds a number with 16 bits (REQ-MAC-026).
    fn word(&mut self, value: usize) -> &mut Self {
        self.put(&(value as u16).to_be_bytes())
    }

    /// Adds a number with 32 bits (REQ-MAC-026).
    fn long(&mut self, value: usize) -> &mut Self {
        self.put(&(value as u32).to_be_bytes())
    }

    /// Leaves out some bytes, which are zero (REQ-MAC-026).
    fn skip(&mut self, count: usize) -> &mut Self {
        self.place += count;
        self
    }

    /// Adds a text after its length (REQ-MAC-026).
    fn text(&mut self, text: &[u8]) -> &mut Self {
        self.put(&[text.len() as u8]).put(text)
    }
}

/// Begins to write at a place (REQ-MAC-026).
fn at(bytes: &mut [u8], place: usize) -> Writer<'_> {
    Writer { bytes, place }
}

/// Writes the first node of a tree, which describes it (REQ-MAC-026).
///
/// `leaves` is 1 if the second node holds names, and 0 for an empty tree.
fn describe_tree(tree: &mut [u8], longest_key: usize, leaves: usize) {
    let nodes = tree.len() / BLOCK_BYTES;
    let bytes = tree.len();
    at(tree, 8).put(&[1, 0]).word(3);
    at(tree, 14)
        .word(leaves)
        .long(leaves)
        .long(leaves * 2)
        .long(leaves)
        .long(leaves)
        .word(BLOCK_BYTES)
        .word(longest_key)
        .long(nodes)
        .long(nodes - 1 - leaves)
        .skip(2)
        .long(bytes);
    // The map of the used nodes is the third record.
    tree[248] = if leaves == 0 { 0x80 } else { 0xC0 };
    // The places of the records are at the end, in the opposite order.
    at(tree, BLOCK_BYTES - 8)
        .word(504)
        .word(248)
        .word(120)
        .word(14);
}

/// Writes the names of an empty volume, which are those of its main folder
/// (REQ-MAC-026).
fn write_names(node: &mut [u8], name: &[u8], seconds: u32) {
    at(node, 8).put(&[0xFF, 1]).word(2);
    let folder = 14;
    let key = 6 + name.len();
    at(node, folder).put(&[key as u8, 0]).long(1).text(name);
    // Every record begins at an even place.
    let data = folder + (key + 1).next_multiple_of(2);
    at(node, data)
        .put(&[1, 0])
        .skip(4)
        .long(2)
        .long(seconds as usize)
        .long(seconds as usize);
    // The second record leads from the number of the folder to its name.
    let link = data + 70;
    at(node, link).put(&[6, 0]).long(2);
    at(node, link + 8).put(&[3, 0]).skip(8).long(1).text(name);
    let end = link + 8 + 46;
    at(node, BLOCK_BYTES - 6).word(end).word(link).word(folder);
}

/// Makes an empty volume with a name (REQ-MAC-026).
///
/// The size is limited to [`MEGABYTES`], and the name to its possible length.
/// `seconds` is the time in the way of the Macintosh.
pub fn create(megabytes: usize, name: &str, seconds: u32) -> Vec<u8> {
    let megabytes = megabytes.clamp(*MEGABYTES.start(), *MEGABYTES.end());
    // Colons separate folders. Other characters have different numbers there.
    let name: Vec<u8> = name
        .bytes()
        .filter(|byte| (b' '..=b'~').contains(byte) && *byte != b':')
        .take(LONGEST_NAME)
        .collect();
    let blocks = (megabytes << 20) / BLOCK_BYTES;
    let unit_blocks = (blocks / MOST_UNITS + 1).next_power_of_two();
    let unit_bytes = unit_blocks * BLOCK_BYTES;
    let map_blocks = (blocks / unit_blocks).div_ceil(8 * BLOCK_BYTES);
    let first = MAP_BLOCK + map_blocks;
    // A copy of the description is in the last block but one.
    let units = (blocks - 2 - first) / unit_blocks;
    let pieces_units = PIECES_BYTES / unit_bytes;
    let catalog_units = CATALOG_BYTES / unit_bytes;
    let used = pieces_units + catalog_units;

    let mut volume = vec![0; blocks * BLOCK_BYTES];
    for unit in 0..used {
        volume[MAP_BLOCK * BLOCK_BYTES + unit / 8] |= 0x80 >> (unit % 8);
    }
    let pieces = first * BLOCK_BYTES;
    let catalog = pieces + PIECES_BYTES;
    describe_tree(&mut volume[pieces..catalog], 7, 0);
    let tree = &mut volume[catalog..catalog + CATALOG_BYTES];
    describe_tree(tree, 37, 1);
    write_names(&mut tree[BLOCK_BYTES..2 * BLOCK_BYTES], &name, seconds);

    let mut description = [0; BLOCK_BYTES];
    at(&mut description, 0)
        .put(b"BD")
        .long(seconds as usize)
        .long(seconds as usize)
        // It was put away properly.
        .word(0x0100)
        .word(0)
        .word(MAP_BLOCK)
        .word(0)
        .word(units)
        .long(unit_bytes)
        .long(unit_bytes * 4)
        .word(first)
        // Smaller numbers of files are for the system.
        .long(16)
        .word(units - used)
        .text(&name);
    at(&mut description, 74)
        .long(PIECES_BYTES)
        .long(CATALOG_BYTES);
    at(&mut description, 130)
        .long(PIECES_BYTES)
        .word(0)
        .word(pieces_units)
        .skip(8)
        .long(CATALOG_BYTES)
        .word(pieces_units)
        .word(catalog_units);
    for block in [DESCRIPTION_BLOCK, blocks - 2] {
        volume[block * BLOCK_BYTES..][..BLOCK_BYTES].copy_from_slice(&description);
    }
    volume
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::HardDisk;

    /// Reads a number with 16 bits (REQ-MAINT-002).
    fn word(data: &[u8], place: usize) -> usize {
        usize::from(data[place]) << 8 | usize::from(data[place + 1])
    }

    /// Checks that the parts of a new volume fit together for the smallest and
    /// the largest size, and that it can be used as a hard disk (REQ-MAC-026).
    #[test]
    fn parts_fit_together() {
        for megabytes in [10, 250, 500] {
            let volume = create(megabytes, "New: Disk", 77);
            assert_eq!(volume.len(), megabytes << 20);
            let description = &volume[1024..1536];
            assert_eq!(description, &volume[volume.len() - 1024..][..512]);
            assert_eq!(&description[36..45], b"\x08New Disk");
            let (units, unit_bytes) = (word(description, 18), word(description, 22));
            let first = word(description, 28);
            assert!(word(description, 14) * 512 + units.div_ceil(8) <= first * 512);
            assert!(first * 512 + units * unit_bytes <= volume.len() - 1024);
            // Nothing larger than a unit is lost at the end.
            assert!(first * 512 + (units + 1) * unit_bytes > volume.len() - 1024);
            let used: u32 = volume[1536..first * 512]
                .iter()
                .map(|b| b.count_ones())
                .sum();
            assert_eq!(word(description, 34) + used as usize, units);
            // The catalog leads to its first names and from there to the end.
            let catalog = first * 512 + word(description, 150) * unit_bytes;
            assert_eq!(volume[catalog + 8], 1);
            let names = &volume[catalog + 512..][..512];
            assert_eq!((names[8], word(names, 10)), (0xFF, 2));
            let places = [510, 508, 506].map(|place| word(names, place));
            assert_eq!(places, [14, 14 + 16 + 70, 14 + 16 + 70 + 54]);
            assert!(HardDisk::from_image(volume).is_ok());
        }
    }
}
