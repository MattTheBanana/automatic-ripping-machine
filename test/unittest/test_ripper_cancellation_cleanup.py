"""Regression tests for cancellation cleanup and database interruption handling."""

from types import SimpleNamespace
from unittest.mock import Mock, patch

import pytest

from arm.models.job import Job
from arm.ripper import utils


def _cancelled_job(tray_open=False):
    drive = SimpleNamespace(
        open=tray_open,
        tray_status=Mock(),
        eject=Mock(return_value=None),
        release_current_job=Mock(),
    )
    job = SimpleNamespace(
        ejected=False,
        drive=drive,
        devpath="/dev/sr0",
        _arm_abort_reason="Optical drive tray was opened during an active disc read.",
    )
    return job, drive


def test_cancelled_job_ejects_when_tray_is_closed_and_auto_eject_is_enabled():
    job, drive = _cancelled_job()

    with patch("arm.models.job.cfg.arm_config", {"AUTO_EJECT": True}):
        Job.eject(job)

    drive.eject.assert_called_once_with()
    drive.release_current_job.assert_called_once_with()
    assert job.ejected is True


def test_cancelled_job_does_not_toggle_tray_that_is_already_open():
    job, drive = _cancelled_job(tray_open=True)

    with patch("arm.models.job.cfg.arm_config", {"AUTO_EJECT": True}):
        Job.eject(job)

    drive.eject.assert_not_called()
    drive.release_current_job.assert_called_once_with()
    assert job.ejected is True


def test_cancelled_job_respects_auto_eject_configuration():
    job, drive = _cancelled_job()

    with patch("arm.models.job.cfg.arm_config", {"AUTO_EJECT": False}):
        Job.eject(job)

    drive.eject.assert_not_called()
    drive.release_current_job.assert_called_once_with()
    assert job.ejected is False


class _InterruptedSession:
    def __init__(self, error):
        self.error = error
        self.rollback_count = 0

    def add(self, _obj):
        pass

    def commit(self):
        raise self.error

    def rollback(self):
        self.rollback_count += 1


@pytest.mark.parametrize("operation", ["add", "update"])
def test_database_helpers_preserve_ripper_cancellation(operation):
    cancellation = utils.RipperException("Received SIGTERM")
    session = _InterruptedSession(cancellation)

    with patch("arm.ripper.utils.db.session", session):
        with pytest.raises(utils.RipperException) as raised:
            if operation == "add":
                utils.database_adder(object())
            else:
                utils.database_updater({"status": "fail"}, SimpleNamespace(job_id=1))

    assert raised.value is cancellation
    assert session.rollback_count == 1
