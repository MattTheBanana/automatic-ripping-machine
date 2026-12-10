"""A rip must fail closed and retain raw output when track moves are incomplete."""

from types import SimpleNamespace

import pytest

import arm.config.config as cfg
from arm.ripper import arm_ripper, utils


class _Tracks(list):
    """Stand-in for the dynamic job.tracks relationship."""

    def filter_by(self, **kwargs):
        return _Tracks(
            track for track in self
            if all(getattr(track, key) == value for key, value in kwargs.items())
        )

    def count(self):
        return len(self)


def _set_attrs(values, job):
    for key, value in values.items():
        setattr(job, key, value)


@pytest.fixture
def series_job(tmp_path, monkeypatch):
    """A series Blu-ray ripped with MakeMKV to raw/, transcoding disabled."""
    raw_dir = tmp_path / "raw" / "Show_1"
    raw_dir.mkdir(parents=True)
    (raw_dir / "title_t00.mkv").write_bytes(b"ripped title")
    config = SimpleNamespace(
        TRANSCODE_PATH=str(tmp_path / "transcode"),
        COMPLETED_PATH=str(tmp_path / "completed"),
        SKIP_TRANSCODE=True,
        NOTIFY_RIP=False,
        NOTIFY_TRANSCODE=False,
        MAINFEATURE=False,
        RIPMETHOD="mkv",
        EXTRAS_SUB="extras",
        DEST_EXT="mkv",
    )
    track = SimpleNamespace(
        filename="title_t00.mkv", source="MakeMKV", main_feature=False, ripped=True,
    )
    job = SimpleNamespace(
        job_id=101,
        config=config,
        video_type="series",
        title="Show",
        title_manual=None,
        year="2020",
        hasnicetitle=True,
        disctype="bluray",
        devpath="/dev/sr0",
        status="active",
        path=None,
        tracks=_Tracks([track]),
        special_features=False,
        special_features_auto=False,
    )

    monkeypatch.setitem(cfg.arm_config, "DELRAWFILES", True)
    monkeypatch.setattr(utils, "check_for_dupe_folder", lambda _dupes, path, _job: path)
    monkeypatch.setattr(utils, "database_updater", _set_attrs)
    for name in ("save_disc_poster", "notify", "scan_emby", "set_permissions"):
        monkeypatch.setattr(utils, name, lambda *_args: None)
    monkeypatch.setattr(arm_ripper.db.session, "commit", lambda: None)
    monkeypatch.setattr(arm_ripper.makemkv, "makemkv", lambda _job: str(raw_dir))
    final_dir = tmp_path / "completed" / "tv" / "Show (2020)"
    return job, raw_dir, final_dir


def test_successful_move_then_raw_cleanup(series_job):
    job, raw_dir, final_dir = series_job

    arm_ripper.rip_visual_media(False, job, "job.log", 0)

    assert (final_dir / "title_t00.mkv").read_bytes() == b"ripped title"
    assert not raw_dir.exists()


def test_destination_collision_keeps_raw_and_fails(series_job):
    job, raw_dir, final_dir = series_job
    final_dir.mkdir(parents=True)
    (final_dir / "title_t00.mkv").write_bytes(b"existing file")

    with pytest.raises(utils.RipperException, match="could not be moved"):
        arm_ripper.rip_visual_media(False, job, "job.log", 0)

    assert (raw_dir / "title_t00.mkv").read_bytes() == b"ripped title"
    assert (final_dir / "title_t00.mkv").read_bytes() == b"existing file"


@pytest.mark.parametrize("kind", ["directory", "dangling_symlink"])
def test_destination_entry_collision_keeps_raw(series_job, kind):
    job, raw_dir, final_dir = series_job
    final_dir.mkdir(parents=True)
    destination = final_dir / "title_t00.mkv"
    if kind == "directory":
        destination.mkdir()
    else:
        destination.symlink_to(final_dir / "missing-target")

    with pytest.raises(utils.RipperException, match="could not be moved"):
        arm_ripper.rip_visual_media(False, job, "job.log", 0)

    assert (raw_dir / "title_t00.mkv").read_bytes() == b"ripped title"
    if kind == "directory":
        assert destination.is_dir()
        assert list(destination.iterdir()) == []
    else:
        assert destination.is_symlink()
        assert not destination.exists()


@pytest.mark.parametrize("video_type", ["series", "movie"])
@pytest.mark.parametrize("filename", ["", None, "   "])
def test_missing_track_filename_keeps_raw_and_fails(series_job, video_type, filename):
    job, raw_dir, _final_dir = series_job
    job.video_type = video_type
    job.tracks[0].filename = filename

    with pytest.raises(utils.RipperException, match="could not be moved"):
        arm_ripper.rip_visual_media(False, job, "job.log", 0)

    assert (raw_dir / "title_t00.mkv").read_bytes() == b"ripped title"


@pytest.mark.parametrize("video_type", ["series", "movie"])
@pytest.mark.parametrize("only_unripped", [False, True])
def test_no_eligible_tracks_keeps_raw_and_fails(series_job, video_type, only_unripped):
    job, raw_dir, _final_dir = series_job
    job.video_type = video_type
    if only_unripped:
        job.tracks[0].ripped = False
    else:
        job.tracks.clear()

    with pytest.raises(utils.RipperException, match="could not be moved"):
        arm_ripper.rip_visual_media(False, job, "job.log", 0)

    assert (raw_dir / "title_t00.mkv").read_bytes() == b"ripped title"


def test_incomplete_track_list_does_not_move_any_files(series_job):
    job, raw_dir, final_dir = series_job
    job.tracks.append(
        SimpleNamespace(filename="", source="MakeMKV", main_feature=False, ripped=True)
    )

    with pytest.raises(utils.RipperException, match="could not be moved"):
        arm_ripper.rip_visual_media(False, job, "job.log", 0)

    assert (raw_dir / "title_t00.mkv").read_bytes() == b"ripped title"
    assert not (final_dir / "title_t00.mkv").exists()


def test_single_movie_track_is_moved_as_main_feature(series_job):
    job, raw_dir, _final_dir = series_job
    job.video_type = "movie"
    movie_dir = raw_dir.parents[1] / "completed" / "movies" / "Show (2020)"

    arm_ripper.rip_visual_media(False, job, "job.log", 0)

    assert (movie_dir / "Show (2020).mkv").read_bytes() == b"ripped title"
    assert not raw_dir.exists()


def test_movie_move_failure_keeps_failed_source_and_attempts_later_tracks(series_job):
    job, raw_dir, _final_dir = series_job
    job.video_type = "movie"
    job.tracks[0].source = "HandBrake"
    job.tracks[0].main_feature = True
    job.tracks.append(
        SimpleNamespace(filename="bonus.mkv", source="HandBrake", main_feature=False, ripped=True)
    )
    (raw_dir / "bonus.mkv").write_bytes(b"bonus title")
    movie_dir = raw_dir.parents[1] / "completed" / "movies" / "Show (2020)"
    movie_dir.mkdir(parents=True)
    destination = movie_dir / "Show (2020).mkv"
    destination.write_bytes(b"existing movie")

    with pytest.raises(utils.RipperException, match="could not be moved"):
        arm_ripper.rip_visual_media(False, job, "job.log", 0)

    assert (raw_dir / "title_t00.mkv").read_bytes() == b"ripped title"
    assert destination.read_bytes() == b"existing movie"
    assert (movie_dir / "extras" / "bonus.mkv").read_bytes() == b"bonus title"


def test_special_feature_movie_still_routes_titles_to_extras(series_job):
    job, raw_dir, _final_dir = series_job
    job.video_type = "movie"
    job.special_features = True
    job.special_features_auto = False
    movie_dir = raw_dir.parents[1] / "completed" / "movies" / "Show (2020)"

    arm_ripper.rip_visual_media(False, job, "job.log", 0)

    assert (movie_dir / "extras" / "title_t00.mkv").read_bytes() == b"ripped title"
    assert not raw_dir.exists()


def test_special_feature_move_failure_keeps_raw(series_job):
    job, raw_dir, _final_dir = series_job
    job.video_type = "movie"
    job.special_features = True
    job.special_features_auto = False
    movie_dir = raw_dir.parents[1] / "completed" / "movies" / "Show (2020)" / "extras"
    movie_dir.mkdir(parents=True)
    (movie_dir / "title_t00.mkv").write_bytes(b"existing feature")

    with pytest.raises(utils.RipperException, match="could not be moved"):
        arm_ripper.rip_visual_media(False, job, "job.log", 0)

    assert (raw_dir / "title_t00.mkv").read_bytes() == b"ripped title"
    assert (movie_dir / "title_t00.mkv").read_bytes() == b"existing feature"


def test_make_mkv_movie_with_empty_output_fails_cleanly(series_job):
    job, raw_dir, _final_dir = series_job
    job.video_type = "movie"
    job.tracks.append(
        SimpleNamespace(filename="bonus.mkv", source="MakeMKV", main_feature=False, ripped=True)
    )
    (raw_dir / "title_t00.mkv").unlink()

    assert arm_ripper.move_files_post(str(raw_dir), job) is False


def test_make_mkv_movie_with_missing_title_keeps_all_raw_files(series_job):
    job, raw_dir, _final_dir = series_job
    job.video_type = "movie"
    job.tracks[0].source = "MakeMKV"
    job.tracks.append(
        SimpleNamespace(filename="bonus.mkv", source="MakeMKV", main_feature=False, ripped=True)
    )

    assert arm_ripper.move_files_post(str(raw_dir), job) is False
    assert (raw_dir / "title_t00.mkv").read_bytes() == b"ripped title"


@pytest.fixture
def data_job(tmp_path, monkeypatch):
    """A data disc whose dd command writes a temporary image."""
    config = SimpleNamespace(
        RAW_PATH=str(tmp_path / "raw"),
        COMPLETED_PATH=str(tmp_path / "completed"),
        LOGPATH=str(tmp_path),
    )
    job = SimpleNamespace(
        label="DATA",
        video_type="unknown",
        devpath="/dev/sr0",
        logfile="job.log",
        config=config,
        status="active",
        errors=None,
    )
    monkeypatch.setitem(cfg.arm_config, "DATA_RIP_PARAMETERS", "")

    def fake_dd(command, shell):
        output = command.split('of="', 1)[1].split('"', 1)[0]
        with open(output, "wb") as image:
            image.write(b"complete disc image")
        return b""

    monkeypatch.setattr(utils.subprocess, "check_output", fake_dd)
    monkeypatch.setattr(utils, "database_updater", _set_attrs)
    return job, tmp_path / "raw" / "DATA"


def test_data_disc_move_failure_preserves_part_image(data_job, monkeypatch):
    job, raw_dir = data_job
    monkeypatch.setattr(utils, "move_files_main", lambda *_args: False)

    assert utils.rip_data(job) is False
    assert (raw_dir / "DATA.part").read_bytes() == b"complete disc image"
    assert job.status == "fail"
