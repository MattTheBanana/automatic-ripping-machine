"""Docker UI binding must support localhost health checks."""

from arm import runui


def test_get_host_binds_all_interfaces_inside_container(monkeypatch):
    monkeypatch.setattr(runui, "is_docker", lambda: True)
    monkeypatch.setitem(runui.cfg.arm_config, "WEBSERVER_IP", "172.16.8.2")

    assert runui.get_host() == "0.0.0.0"


def test_get_host_preserves_configured_address_outside_container(monkeypatch):
    monkeypatch.setattr(runui, "is_docker", lambda: False)
    monkeypatch.setitem(runui.cfg.arm_config, "WEBSERVER_IP", "192.0.2.10")

    assert runui.get_host() == "192.0.2.10"
