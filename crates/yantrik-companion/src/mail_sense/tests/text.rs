//! The judge's read of one mail, over the fake service of the parent's tests.

use yantrik_ipc_contracts::email::method;

use super::*;

/// The judge's read of one mail: the service's answer as the judge's own words, and a failure is only that.
#[test]
fn the_text_of_a_mail_reaches_the_judge_as_it_is_and_every_failure_is_only_a_failure() {
    use crate::mail_judge::Read;
    let _t = turn();
    let svc = Svc::new(vec![]);
    svc.install();
    assert!(matches!(text_for_judge("m1"), Read::Text { subject, body, cut: true } if subject.contains(MARK) && body.contains(MARK)));
    assert!(matches!(text_for_judge("gone"), Read::Gone));
    assert!(matches!(text_for_judge("off"), Read::Disabled));
    assert!(matches!(text_for_judge("fail"), Read::Failed), "the service's error text could hold the mail's");
    assert!(matches!(text_for_judge("odd"), Read::Failed), "an answer this build cannot read");
    assert_eq!(svc.count(method::TEXT_FOR_JUDGE), 5);
    seam::remove();
}
