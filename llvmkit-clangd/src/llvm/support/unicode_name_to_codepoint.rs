//! Scalar name lookup from `llvm/lib/Support/UnicodeNameToCodepoint.cpp`.

include!(concat!(env!("OUT_DIR"), "/unicode_names.rs"));

struct Node {
    is_root: bool,
    // `Node::Value` and `Node::ChildrenOffset` use sentinels upstream.
    value: Option<u32>,
    children_offset: Option<usize>,
    has_sibling: bool,
    size: usize,
    name: &'static [u8],
}

impl Node {
    // `createRoot` synthesizes the node rather than reading a record at zero.
    const fn root() -> Self {
        Self {
            is_root: true,
            value: None,
            children_offset: Some(1),
            has_sibling: false,
            size: 1,
            name: b"",
        }
    }
}

fn unpack_three([high, middle, low]: [u8; 3]) -> u32 {
    u32::from_be_bytes([0, high, middle, low])
}

// `readNode`: offsets are relative to the generated index and dictionary.
fn read_node(origin: usize) -> Option<Node> {
    if origin == 0 {
        return Some(Node::root());
    }

    let record = UNICODE_INDEX.get(origin..)?;
    let (&name_info, mut remaining) = record.split_first()?;
    // Preserve the check after reading NameInfo, including index padding.
    if origin + 1 + 6 >= UNICODE_INDEX_SIZE {
        return None;
    }

    let long_name = name_info & 0x40 != 0;
    let has_value = name_info & 0x80 != 0;
    let size = usize::from(name_info & !0xC0);
    let name = if long_name {
        let (offset, tail) = remaining.split_first_chunk::<2>()?;
        remaining = tail;
        let offset = usize::from(u16::from_be_bytes(*offset));
        UNICODE_DICTIONARY.get(offset..offset + size)?
    } else {
        UNICODE_DICTIONARY.get(size..size + 1)?
    };

    let mut children_offset = 0;
    let value;
    let has_sibling;
    if has_value {
        let (packed, tail) = remaining.split_first_chunk::<3>()?;
        remaining = tail;
        let packed = unpack_three(*packed);
        value = Some(packed >> 3);
        let has_children = packed & 0x02 != 0;
        has_sibling = packed & 0x01 != 0;
        if has_children {
            let (offset, tail) = remaining.split_first_chunk::<3>()?;
            remaining = tail;
            children_offset = unpack_three(*offset);
        }
    } else {
        let (&high, tail) = remaining.split_first()?;
        remaining = tail;
        value = None;
        has_sibling = high & 0x80 != 0;
        let has_children = high & 0x40 != 0;
        let high = high & !0xC0;
        if has_children {
            let (&[middle, low], tail) = remaining.split_first_chunk::<2>()?;
            remaining = tail;
            children_offset = unpack_three([high, middle, low]);
        }
    }
    let children_offset = usize::try_from(children_offset).ok()?;

    Some(Node {
        is_root: false,
        value,
        children_offset: (children_offset != 0).then_some(children_offset),
        has_sibling,
        size: record.len() - remaining.len(),
        name,
    })
}

// `startsWith`'s IgnoreSpaces lambda implements UAX44-LM2 using ASCII bytes.
fn ignore_spaces<'name>(mut name: &'name [u8], previous: &mut u8, prefix: bool) -> &'name [u8] {
    while let Some((&byte, tail)) = name.split_first() {
        let ignore = byte == b' '
            || byte == b'_'
            || (byte == b'-'
                && previous.is_ascii_alphanumeric()
                && (tail.first().is_some_and(u8::is_ascii_alphanumeric)
                    || (tail.is_empty() && prefix)));
        *previous = byte;
        if !ignore {
            break;
        }
        name = tail;
    }
    name
}

// `startsWith`: on failure no caller uses the consumed width, but the prior
// byte must be restored. Only the needle can be an algorithmic-name prefix.
fn starts_with(
    mut name: &[u8],
    mut needle: &[u8],
    strict: bool,
    previous: &mut u8,
    prefix: bool,
) -> Option<usize> {
    if strict {
        return name.starts_with(needle).then_some(needle.len());
    }
    let Some(&first_needle_byte) = needle.first() else {
        return Some(0);
    };

    let original_length = name.len();
    let original_previous = *previous;
    let mut previous_needle = first_needle_byte;
    loop {
        name = ignore_spaces(name, previous, false);
        needle = ignore_spaces(needle, &mut previous_needle, prefix);
        let Some((&needle_byte, needle_tail)) = needle.split_first() else {
            return Some(original_length - name.len());
        };
        let Some((&name_byte, name_tail)) = name.split_first() else {
            break;
        };
        if !needle_byte.eq_ignore_ascii_case(&name_byte) {
            break;
        }
        needle = needle_tail;
        name = name_tail;
    }
    *previous = original_previous;
    None
}

// `BufferType` only needs stack space here: the generated dictionary declares
// the maximum spelling length, and compareNode appends only on a match.
struct TrieSpelling {
    bytes: [u8; UNICODE_LARGEST_NAME_SIZE],
    length: usize,
}

impl TrieSpelling {
    fn append_reversed(&mut self, name: &[u8]) {
        let end = self.length + name.len();
        if let Some(output) = self.bytes.get_mut(self.length..end) {
            for (output_byte, name_byte) in output.iter_mut().zip(name.iter().rev()) {
                *output_byte = *name_byte;
            }
            self.length = end;
        }
    }

    fn reverse(&mut self) {
        self.bytes[..self.length].reverse();
    }
}

// `compareNode`: propagate the decoded node even on a mismatch so its caller
// can advance over the physical record to the next sibling.
fn compare_node(
    offset: usize,
    name: &[u8],
    strict: bool,
    mut previous: u8,
    spelling: &mut TrieSpelling,
) -> Option<(Node, Option<u32>)> {
    let node = read_node(offset)?;
    let consumed = if node.is_root {
        0
    } else if let Some(consumed) = starts_with(name, node.name, strict, &mut previous, false) {
        consumed
    } else {
        return Some((node, None));
    };
    let rest = &name[consumed..];

    if rest.is_empty()
        && let Some(value) = node.value
    {
        return Some((node, Some(value)));
    }

    if let Some(mut child_offset) = node.children_offset {
        while let Some((child, found)) =
            compare_node(child_offset, rest, strict, previous, spelling)
        {
            if let Some(value) = found {
                spelling.append_reversed(child.name);
                return Some((node, Some(value)));
            }
            child_offset += child.size;
            if !child.has_sibling {
                break;
            }
        }
    }
    Some((node, None))
}

// `HangulSyllables`, split into columns in the original row order. Empty
// syllables remain candidates; the unused null cells were outside the counts.
const HANGUL_LEADING: &[&[u8]] = &[
    b"G", b"GG", b"N", b"D", b"DD", b"R", b"M", b"B", b"BB", b"S", b"SS", b"", b"J", b"JJ", b"C",
    b"K", b"T", b"P", b"H",
];
const HANGUL_VOWEL: &[&[u8]] = &[
    b"A", b"AE", b"YA", b"YAE", b"EO", b"E", b"YEO", b"YE", b"O", b"WA", b"WAE", b"OE", b"YO",
    b"U", b"WEO", b"WE", b"WI", b"YU", b"EU", b"YI", b"I",
];
const HANGUL_TRAILING: &[&[u8]] = &[
    b"", b"G", b"GG", b"GS", b"N", b"NJ", b"NH", b"D", b"L", b"LG", b"LM", b"LB", b"LS", b"LT",
    b"LP", b"LH", b"M", b"B", b"BS", b"S", b"SS", b"NG", b"J", b"C", b"K", b"T", b"P", b"H",
];

// `findSyllable`: compare candidate literal length to the prior *consumed*
// width, which can include ignored bytes in loose mode.
fn find_syllable(
    name: &mut &[u8],
    strict: bool,
    previous: &mut u8,
    syllables: &[&[u8]],
) -> Option<u32> {
    let input = *name;
    let mut best = None;
    for (index, syllable) in syllables.iter().enumerate() {
        if best.is_some_and(|(width, _, _)| syllable.len() <= width) {
            continue;
        }
        let mut candidate_previous = *previous;
        if let Some(width) = starts_with(input, syllable, strict, &mut candidate_previous, false) {
            best = Some((width, index, candidate_previous));
        }
    }
    let (width, index, matched_previous) = best?;
    *previous = matched_previous;
    *name = &input[width..];
    u32::try_from(index).ok()
}

// `nameToHangulCodePoint`: only the scalar is needed, not the canonical spelling
// used by Clang's loose-match diagnostics.
fn name_to_hangul_code_point(name: &[u8], strict: bool) -> Option<u32> {
    let mut previous = 0;
    let consumed = starts_with(name, b"HANGUL SYLLABLE ", strict, &mut previous, false)?;
    let mut rest = &name[consumed..];
    let leading = find_syllable(&mut rest, strict, &mut previous, HANGUL_LEADING);
    let vowel = find_syllable(&mut rest, strict, &mut previous, HANGUL_VOWEL);
    let trailing = find_syllable(&mut rest, strict, &mut previous, HANGUL_TRAILING);
    if let (Some(leading), Some(vowel), Some(trailing), []) = (leading, vowel, trailing, rest) {
        return Some(0xAC00 + (leading * 21 + vowel) * 28 + trailing);
    }
    None
}

// `GeneratedNamesDataTable` in upstream order (some prefixes span several ranges).
const GENERATED_NAMES: &[(&[u8], u64, u64)] = &[
    (b"CJK UNIFIED IDEOGRAPH-", 0x3400, 0x4DBF),
    (b"CJK UNIFIED IDEOGRAPH-", 0x4E00, 0x9FFF),
    (b"CJK UNIFIED IDEOGRAPH-", 0x20000, 0x2A6DF),
    (b"CJK UNIFIED IDEOGRAPH-", 0x2A700, 0x2B73F),
    (b"CJK UNIFIED IDEOGRAPH-", 0x2B740, 0x2B81E),
    (b"CJK UNIFIED IDEOGRAPH-", 0x2B820, 0x2CEAD),
    (b"CJK UNIFIED IDEOGRAPH-", 0x2CEB0, 0x2EBE0),
    (b"CJK UNIFIED IDEOGRAPH-", 0x2EBF0, 0x2EE5D),
    (b"CJK UNIFIED IDEOGRAPH-", 0x30000, 0x3134A),
    (b"CJK UNIFIED IDEOGRAPH-", 0x31350, 0x323AF),
    (b"CJK UNIFIED IDEOGRAPH-", 0x323B0, 0x33479),
    (b"EGYPTIAN HIEROGLYPH-", 0x13460, 0x143FA),
    (b"TANGUT IDEOGRAPH-", 0x17000, 0x187F7),
    (b"TANGUT IDEOGRAPH-", 0x18D00, 0x18D08),
    (b"KHITAN SMALL SCRIPT CHARACTER-", 0x18B00, 0x18CD5),
    (b"NUSHU CHARACTER-", 0x1B170, 0x1B2FB),
    (b"SEAL CHARACTER-", 0x3D000, 0x3FC3F),
    (b"CJK COMPATIBILITY IDEOGRAPH-", 0xF900, 0xFA6D),
    (b"CJK COMPATIBILITY IDEOGRAPH-", 0xFA70, 0xFAD9),
    (b"CJK COMPATIBILITY IDEOGRAPH-", 0x2F800, 0x2FA1D),
];

// `StringRef.cpp::getAsUnsignedInteger`, specialized to radix 16: no auto-
// detected radix, no signs, and the entire suffix must be consumed.
fn parse_unsigned_hexadecimal(number: &[u8]) -> Option<u64> {
    if number.is_empty() {
        return None;
    }
    let mut value = 0u64;
    for &byte in number {
        let digit = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'z' => byte - b'a' + 10,
            b'A'..=b'Z' => byte - b'A' + 10,
            _ => return None,
        };
        if digit >= 16 {
            return None;
        }
        value = value.checked_mul(16)?.checked_add(u64::from(digit))?;
    }
    Some(value)
}

fn name_to_generated_code_point(name: &[u8], strict: bool) -> Option<u32> {
    for &(prefix, start, end) in GENERATED_NAMES {
        let mut previous = 0;
        let Some(consumed) = starts_with(name, prefix, strict, &mut previous, true) else {
            continue;
        };
        let number = &name[consumed..];
        if strict && number.iter().any(|&byte| matches!(byte, b'a'..=b'f')) {
            return None;
        }
        let Some(value) = parse_unsigned_hexadecimal(number) else {
            continue;
        };
        if value < start || value > end {
            continue;
        }
        return u32::try_from(value).ok();
    }
    None
}

fn name_to_codepoint(name: &[u8], strict: bool) -> Option<u32> {
    if name.is_empty() {
        return None;
    }
    if let Some(value) = name_to_hangul_code_point(name, strict)
        .or_else(|| name_to_generated_code_point(name, strict))
    {
        return Some(value);
    }

    let mut spelling = TrieSpelling {
        bytes: [0; UNICODE_LARGEST_NAME_SIZE],
        length: 0,
    };
    let (_, value) = compare_node(0, name, strict, 0, &mut spelling)?;
    let value = value?;
    spelling.reverse();
    // UAX44-LM2 preserves the medial hyphen only for HANGUL JUNGSEONG O-E.
    if !strict
        && value == 0x116C
        && name
            .windows(3)
            .any(|window| window.eq_ignore_ascii_case(b"O-E"))
    {
        return Some(0x1180);
    }
    Some(value)
}

pub(crate) fn name_to_codepoint_strict(name: &[u8]) -> Option<u32> {
    name_to_codepoint(name, true)
}

pub(crate) fn name_to_codepoint_loose(name: &[u8]) -> Option<u32> {
    name_to_codepoint(name, false)
}
