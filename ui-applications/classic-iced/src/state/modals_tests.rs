use super::*;

#[test]
fn informational_modals_dismiss_on_backdrop_and_decision_modals_do_not() {
    let help = ActiveModal::Help {
        content: HelpModalContent::Loading,
    };
    let about = ActiveModal::About;
    let degraded = ActiveModal::DegradedSettingsDiagnostics;
    let decision = ActiveModal::Decision {
        kind: DecisionKind::CancelActiveWorkAndExit,
        title: "Cancel active scan?".to_string(),
        body: "A scan is currently running.".to_string(),
        confirm_label: "Cancel Scan & Exit".to_string(),
        cancel_label: "Keep Running".to_string(),
    };

    assert_eq!(help.tier(), ModalTier::Informational);
    assert!(help.dismisses_on_backdrop());

    assert_eq!(about.tier(), ModalTier::Informational);
    assert!(about.dismisses_on_backdrop());

    assert_eq!(degraded.tier(), ModalTier::Informational);
    assert!(degraded.dismisses_on_backdrop());

    assert_eq!(decision.tier(), ModalTier::Decision);
    assert!(!decision.dismisses_on_backdrop());
}
