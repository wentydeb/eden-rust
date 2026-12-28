// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SendOneWordOperation {
    Unknown = 0,
    FlushPrefetchBuffer = 1,
    DataSyncBarrier = 2,
    DataMemoryBarrier = 3,
    ThreadUprw = 4,
}

pub(crate) fn classify_send_one_word(two: u8, opc1: u32, crn: u32, crm: u32, opc2: u32) -> u8 {
    if two != 0 {
        return SendOneWordOperation::Unknown as u8;
    }

    match (crn, opc1, crm, opc2) {
        (7, 0, 5, 4) => SendOneWordOperation::FlushPrefetchBuffer as u8,
        (7, 0, 10, 4) => SendOneWordOperation::DataSyncBarrier as u8,
        (7, 0, 10, 5) => SendOneWordOperation::DataMemoryBarrier as u8,
        (13, 0, 0, 2) => SendOneWordOperation::ThreadUprw as u8,
        _ => SendOneWordOperation::Unknown as u8,
    }
}

#[cfg(test)]
mod tests {
    use super::classify_send_one_word;

    fn reference(two: u8, opc1: u32, crn: u32, crm: u32, opc2: u32) -> u8 {
        if two != 0 || opc1 != 0 {
            return 0;
        }
        match (crn, crm, opc2) {
            (7, 5, 4) => 1,
            (7, 10, 4) => 2,
            (7, 10, 5) => 3,
            (13, 0, 2) => 4,
            _ => 0,
        }
    }

    #[test]
    fn classifies_the_four_supported_operations() {
        assert_eq!(classify_send_one_word(0, 0, 7, 5, 4), 1);
        assert_eq!(classify_send_one_word(0, 0, 7, 10, 4), 2);
        assert_eq!(classify_send_one_word(0, 0, 7, 10, 5), 3);
        assert_eq!(classify_send_one_word(0, 0, 13, 0, 2), 4);
    }

    #[test]
    fn rejects_near_matches_and_two_word_forms() {
        assert_eq!(classify_send_one_word(1, 0, 7, 5, 4), 0);
        assert_eq!(classify_send_one_word(0, 1, 7, 5, 4), 0);
        assert_eq!(classify_send_one_word(0, 0, 7, 5, 5), 0);
        assert_eq!(classify_send_one_word(0, 0, 7, 10, 6), 0);
        assert_eq!(classify_send_one_word(0, 0, 13, 0, 3), 0);
    }

    #[test]
    fn exhaustive_small_field_space_matches_reference_rules() {
        for two in 0..=1 {
            for opc1 in 0..=2 {
                for crn in 0..=15 {
                    for crm in 0..=15 {
                        for opc2 in 0..=7 {
                            assert_eq!(
                                classify_send_one_word(two, opc1, crn, crm, opc2),
                                reference(two, opc1, crn, crm, opc2),
                                "two={two}, opc1={opc1}, crn={crn}, crm={crm}, opc2={opc2}"
                            );
                        }
                    }
                }
            }
        }
    }
}
