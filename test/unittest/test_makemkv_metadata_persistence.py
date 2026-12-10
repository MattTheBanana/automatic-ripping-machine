"""Regression tests for MakeMKV metadata persistence and SQLite retry behavior."""

from types import SimpleNamespace
from unittest.mock import Mock

import pytest

from arm.ripper import makemkv, utils


def test_track_info_processor_persists_parsed_titles(monkeypatch):
    job = SimpleNamespace(
        job_id=17,
        config=SimpleNamespace(MINLENGTH=0),
        no_of_titles=None,
    )
    persisted = []
    monkeypatch.setattr(utils, "put_track", lambda *args: persisted.append(args) or True)
    monkeypatch.setattr(utils, "database_updater", lambda values, target: (target.__dict__.update(values) or True))
    messages = [
        makemkv.Titles(1),
        makemkv.TInfo(makemkv.TrackID.FILENAME, 0, "episode-01.mkv", 0),
        makemkv.TInfo(makemkv.TrackID.DURATION, 0, "0:22:30", 0),
    ]
    monkeypatch.setattr(makemkv, "makemkv_info", lambda *_args, **_kwargs: iter(messages))

    processor = makemkv.TrackInfoProcessor(job, 0)
    processor.process_messages()

    assert processor.titles_reported == 1
    assert processor.tracks_added == 1
    assert len(persisted) == 1
    assert persisted[0][1] == 0
    assert persisted[0][7] == "episode-01.mkv"


def test_track_info_processor_rejects_title_count_without_track_metadata(monkeypatch):
    job = SimpleNamespace(
        job_id=18,
        config=SimpleNamespace(MINLENGTH=0),
        no_of_titles=None,
    )
    monkeypatch.setattr(
        makemkv, "makemkv_info",
        lambda *_args, **_kwargs: iter([makemkv.Titles(21)]),
    )
    monkeypatch.setattr(utils, "database_updater", lambda values, target: (target.__dict__.update(values) or True))

    processor = makemkv.TrackInfoProcessor(job, 0)
    with pytest.raises(utils.RipperException, match="could not parse and save"):
        processor.process_messages()


def test_database_adder_rolls_back_before_retry(monkeypatch):
    session = SimpleNamespace(
        add=Mock(),
        commit=Mock(side_effect=[RuntimeError("database is locked"), None]),
        rollback=Mock(),
    )
    monkeypatch.setattr(utils.db, "session", session)
    record = object()

    assert utils.database_adder(record) is True
    assert session.add.call_count == 2
    assert session.commit.call_count == 2
    session.rollback.assert_called_once_with()


def test_database_updater_rolls_back_and_reapplies_values(monkeypatch):
    session = SimpleNamespace(
        commit=Mock(side_effect=[RuntimeError("database is locked"), None]),
        rollback=Mock(),
    )
    monkeypatch.setattr(utils.db, "session", session)
    job = SimpleNamespace(job_id=19, status="old")

    assert utils.database_updater({"status": "new"}, job, wait_time=2) is True
    assert job.status == "new"
    assert session.commit.call_count == 2
    session.rollback.assert_called_once_with()


def test_database_adder_raises_when_write_never_succeeds(monkeypatch):
    session = SimpleNamespace(
        add=Mock(),
        commit=Mock(side_effect=RuntimeError("database is locked")),
        rollback=Mock(),
    )
    monkeypatch.setattr(utils.db, "session", session)
    monkeypatch.setattr(utils.time, "sleep", lambda *_args: None)

    with pytest.raises(RuntimeError, match="Database remained locked"):
        utils.database_adder(object())

    assert session.rollback.call_count == 90
