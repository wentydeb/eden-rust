//! Pure Maxwell shader control-flow opcode classifiers.

include!(concat!(env!("OUT_DIR"), "/maxwell_flow_opcodes.rs"));

pub(super) fn opcode_token(opcode: u32) -> Option<u8> {
    match opcode {
        OP_SSY | OP_SYNC => Some(0),
        OP_PBK | OP_BRK => Some(1),
        OP_PEXIT | OP_EXIT => Some(2),
        OP_PRET | OP_RET | OP_CAL => Some(3),
        OP_PCNT | OP_CONT => Some(4),
        OP_PLONGJMP | OP_LONGJMP => Some(5),
        _ => None,
    }
}

pub(super) fn is_absolute_jump(opcode: u32) -> bool {
    matches!(opcode, OP_JCAL | OP_JMP | OP_JMX)
}

pub(super) fn has_flow_test(opcode: u32) -> Option<bool> {
    match opcode {
        OP_BRA | OP_BRX | OP_EXIT | OP_JMP | OP_JMX | OP_KIL | OP_BRK | OP_CONT | OP_LONGJMP
        | OP_RET | OP_SYNC => Some(true),
        OP_CAL | OP_JCAL => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opcode_stack_tokens_match_legacy_groups() {
        for opcode in [OP_SSY, OP_SYNC] {
            assert_eq!(opcode_token(opcode), Some(0));
        }
        for opcode in [OP_PBK, OP_BRK] {
            assert_eq!(opcode_token(opcode), Some(1));
        }
        for opcode in [OP_PEXIT, OP_EXIT] {
            assert_eq!(opcode_token(opcode), Some(2));
        }
        for opcode in [OP_PRET, OP_RET, OP_CAL] {
            assert_eq!(opcode_token(opcode), Some(3));
        }
        for opcode in [OP_PCNT, OP_CONT] {
            assert_eq!(opcode_token(opcode), Some(4));
        }
        for opcode in [OP_PLONGJMP, OP_LONGJMP] {
            assert_eq!(opcode_token(opcode), Some(5));
        }
        assert_eq!(opcode_token(u32::MAX), None);
    }

    #[test]
    fn absolute_jump_classifier_matches_legacy_cases() {
        for opcode in [OP_JCAL, OP_JMP, OP_JMX] {
            assert!(is_absolute_jump(opcode));
        }
        for opcode in [OP_BRA, OP_BRX, OP_RET, OP_CAL, u32::MAX] {
            assert!(!is_absolute_jump(opcode));
        }
    }

    #[test]
    fn flow_test_classifier_distinguishes_false_from_invalid() {
        for opcode in [
            OP_BRA, OP_BRX, OP_EXIT, OP_JMP, OP_JMX, OP_KIL, OP_BRK, OP_CONT, OP_LONGJMP, OP_RET,
            OP_SYNC,
        ] {
            assert_eq!(has_flow_test(opcode), Some(true));
        }
        for opcode in [OP_CAL, OP_JCAL] {
            assert_eq!(has_flow_test(opcode), Some(false));
        }
        assert_eq!(has_flow_test(u32::MAX), None);
    }
}
