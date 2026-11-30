"""Exercise the native QA exit trap without mounting or deleting anything."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


SOURCE = Path(__file__).with_name("linux-native.sh")


class NativeProfileCleanup(unittest.TestCase):
    def run_trap(self, mount="", unmount=0, status=0, remove=0, still_mounted=False):
        source = SOURCE.read_text()
        start = source.index('\n', source.index('qa_profile="$(mktemp')) + 1
        end = source.index('mkdir -p "$qa_profile"', start)
        with tempfile.TemporaryDirectory() as temporary:
            events = Path(temporary) / "events"
            script = r'''
set -euo pipefail
qa_profile=/owned-fixture-profile
mounted="$MOUNT_KIND"
findmnt() {
  [[ -n "$mounted" ]] || return 1
  [[ "${!#}" == /owned-fixture-profile/runtime/doc ]] || exit 90
  printf '%s\n' "$mounted"
}
fusermount3() {
  printf 'unmount %s\n' "$*" >> "$EVENTS"
  [[ "$UNMOUNT_STATUS" == 0 ]] || return "$UNMOUNT_STATUS"
  if [[ "$STILL_MOUNTED" == 0 ]]; then mounted=''; fi
}
rm() {
  printf 'remove %s\n' "$*" >> "$EVENTS"
  [[ -z "$mounted" ]] || return 1
  return "$REMOVE_STATUS"
}
'''
            script += source[start:end] + '\nexit "$QA_STATUS"\n'
            result = subprocess.run(["bash", "-c", script], text=True, capture_output=True,
                                    env={**os.environ, "EVENTS": str(events), "MOUNT_KIND": mount,
                                         "UNMOUNT_STATUS": str(unmount), "QA_STATUS": str(status),
                                         "REMOVE_STATUS": str(remove), "STILL_MOUNTED": str(int(still_mounted))})
            return result, events.read_text().splitlines() if events.exists() else []

    def test_document_portal_is_unmounted_before_removal(self):
        result, events = self.run_trap(mount="fuse.portal")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(events, ["unmount -u -- /owned-fixture-profile/runtime/doc",
                                  "remove -rf --one-file-system -- /owned-fixture-profile"])

    def test_unmounted_profile_is_removed_without_unmount(self):
        result, events = self.run_trap()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(events, ["remove -rf --one-file-system -- /owned-fixture-profile"])

    def test_cleanup_cannot_turn_failed_assertions_into_success(self):
        result, _ = self.run_trap(mount="fuse.portal", status=7)
        self.assertEqual(result.returncode, 7, result.stderr)

    def test_unknown_or_busy_mount_is_retained_and_reported(self):
        for options in ({"mount": "ext4"}, {"mount": "fuse.portal", "unmount": 1},
                        {"mount": "fuse.portal", "still_mounted": True}):
            with self.subTest(options=options):
                result, events = self.run_trap(**options)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertFalse(any(event.startswith("remove") for event in events))
                self.assertIn("QA profile retained", result.stderr)

    def test_removal_failure_is_reported_without_changing_acceptance_result(self):
        result, _ = self.run_trap(remove=1)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("QA profile cleanup incomplete", result.stderr)


if __name__ == "__main__":
    unittest.main()
