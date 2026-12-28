//! ARM debugger watchpoint matching, kept byte-layout compatible with the C++ watchpoint record.

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DebugWatchpoint {
    pub start_address: u64,
    pub end_address: u64,
    pub access_type: u8,
}

pub fn matching_watchpoint_index(
    watchpoints: &[DebugWatchpoint],
    addr: u64,
    size: u64,
    access_type: u8,
) -> Option<usize> {
    let start_address = addr;
    // C++ u64 addition wraps modulo 2^64; preserve its exact behavior.
    let end_address = addr.wrapping_add(size);

    watchpoints.iter().position(|watch| {
        end_address > watch.start_address
            && start_address < watch.end_address
            && (access_type & watch.access_type) != 0
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repr_c_layout_matches_cpp_watchpoint_record() {
        assert_eq!(std::mem::size_of::<DebugWatchpoint>(), 24);
        assert_eq!(std::mem::align_of::<DebugWatchpoint>(), 8);
        assert_eq!(std::mem::offset_of!(DebugWatchpoint, start_address), 0);
        assert_eq!(std::mem::offset_of!(DebugWatchpoint, end_address), 8);
        assert_eq!(std::mem::offset_of!(DebugWatchpoint, access_type), 16);
    }

    #[test]
    fn matches_half_open_ranges_masks_access_types_and_first_entry() {
        let watchpoints = [
            DebugWatchpoint {
                start_address: 0x100,
                end_address: 0x110,
                access_type: 0x01,
            },
            DebugWatchpoint {
                start_address: 0x108,
                end_address: 0x118,
                access_type: 0x02,
            },
        ];

        assert_eq!(
            matching_watchpoint_index(&watchpoints, 0x10f, 1, 0x01),
            Some(0)
        );
        assert_eq!(
            matching_watchpoint_index(&watchpoints, 0x10f, 1, 0x02),
            Some(1)
        );
        assert_eq!(
            matching_watchpoint_index(&watchpoints, 0x110, 4, 0x01),
            None
        );
        assert_eq!(
            matching_watchpoint_index(&watchpoints, 0x100, 4, 0x04),
            None
        );
        assert_eq!(
            matching_watchpoint_index(&watchpoints, 0x100, 4, 0x03),
            Some(0)
        );
    }

    #[test]
    fn preserves_legacy_zero_size_and_wrapping_add_semantics() {
        let watchpoints = [DebugWatchpoint {
            start_address: 0,
            end_address: u64::MAX,
            access_type: 0x01,
        }];

        // The legacy overlap predicate reports a zero-size access inside a watchpoint.
        assert_eq!(matching_watchpoint_index(&watchpoints, 1, 0, 0x01), Some(0));
        // addr + size wraps as unsigned C++ arithmetic before the overlap checks.
        assert_eq!(
            matching_watchpoint_index(&watchpoints, u64::MAX - 2, 8, 0x01),
            Some(0)
        );
        assert_eq!(matching_watchpoint_index(&watchpoints, 1, 1, 0), None);
    }

    #[test]
    fn differential_matches_legacy_predicate_for_deterministic_inputs() {
        let mut state = 0x7b31_d2a4_96e8_05c1u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };

        for _ in 0..50_000 {
            let mut watchpoints = [DebugWatchpoint {
                start_address: 0,
                end_address: 0,
                access_type: 0,
            }; 4];
            for watch in &mut watchpoints {
                watch.start_address = next();
                watch.end_address = next();
                watch.access_type = next() as u8 & 0x03;
            }
            let addr = next();
            let size = next();
            let access_type = next() as u8 & 0x03;
            let end_address = addr.wrapping_add(size);
            let expected = watchpoints.iter().position(|watch| {
                !(end_address <= watch.start_address || addr >= watch.end_address)
                    && (access_type & watch.access_type) != 0
            });

            assert_eq!(
                matching_watchpoint_index(&watchpoints, addr, size, access_type),
                expected
            );
        }
    }
}
