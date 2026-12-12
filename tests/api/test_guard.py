"""The guard of wequant serve against other web pages: the Host must name this server, an API request must carry
this start's token, and a write must be JSON (the import upload excepted). A stub app stands behind the guard."""

import json
import logging

import pytest
from fastapi.testclient import TestClient

from wequant.api import server
from wequant.api.guard import Guard, MaskToken, hosts
from wequant.service import ErrorBody

TOKEN = "t0ken"
PORT = 8731
JSON = {"Content-Type": "application/json"}


async def stub(scope, receive, send):
    """The app behind the guard: 200 "passed" to whatever reaches it."""
    await send({"type": "http.response.start", "status": 200, "headers": []})
    await send({"type": "http.response.body", "body": b"passed"})


@pytest.fixture
def client():
    return TestClient(Guard(stub, TOKEN, hosts("127.0.0.1", PORT)), base_url=f"http://127.0.0.1:{PORT}")


def refused(response) -> tuple[int, str]:
    return response.status_code, ErrorBody.model_validate_json(response.text).detail[0].code


def test_a_request_with_the_token_and_json_passes(client):
    assert client.post("/api/labels", content="{}", headers=JSON | {"X-WeQuant-Token": TOKEN}).text == "passed"


@pytest.mark.parametrize("given", [{}, {"X-WeQuant-Token": "wrong"}])
def test_an_api_request_without_the_right_token_is_refused(client, given):
    assert refused(client.post("/api/labels", content="{}", headers=JSON | given)) == (403, "wrong_token")


@pytest.mark.parametrize("path", ["/", "/api/token", "/api/labels"])
def test_a_host_that_is_not_this_server_is_refused_on_every_path(client, path):
    headers = {"Host": f"attacker.example:{PORT}", "X-WeQuant-Token": TOKEN}
    assert refused(client.get(path, headers=headers)) == (403, "wrong_host")


def test_a_write_that_is_not_json_is_refused(client):
    headers = {"Content-Type": "text/plain", "X-WeQuant-Token": TOKEN}
    assert refused(client.post("/api/labels", content="{}", headers=headers)) == (415, "wrong_content_type")


def test_the_import_upload_needs_the_token_but_no_json(client):
    upload = {"Content-Type": "application/octet-stream"}
    assert (
        client.put("/api/imports/a.wqrun", content=b"x", headers=upload | {"X-WeQuant-Token": TOKEN}).text == "passed"
    )
    assert refused(client.put("/api/imports/a.wqrun", content=b"x", headers=upload)) == (403, "wrong_token")


def test_only_a_get_may_carry_the_token_in_its_query(client):
    assert client.get(f"/api/jobs/1/events?token={TOKEN}").text == "passed"
    assert refused(client.post(f"/api/labels?token={TOKEN}", content="{}", headers=JSON)) == (403, "wrong_token")


def test_the_frontend_needs_no_token(client):
    assert client.get("/runs/3").text == "passed"


def test_the_token_is_answered_without_cors_and_not_cached(client):
    response = client.get("/api/token", headers={"Origin": "http://attacker.example"})
    assert response.json() == {"token": TOKEN} and response.headers["cache-control"] == "no-store"
    assert "access-control-allow-origin" not in response.headers


def test_the_hosts_are_the_loopback_names_and_a_named_bound_address():
    assert hosts("127.0.0.1", 1) == {"127.0.0.1:1", "localhost:1", "[::1]:1"}
    assert "192.168.1.5:1" in hosts("192.168.1.5", 1) and "0.0.0.0:1" not in hosts("0.0.0.0", 1)


def test_the_access_log_shows_no_token():
    args = ("127.0.0.1:50000", "GET", f"/api/jobs/1/events?token={TOKEN}&x=1", "1.1", 200)
    record = logging.LogRecord("uvicorn.access", logging.INFO, "", 0, '%s - "%s %s HTTP/%s" %d', args, None)
    MaskToken().filter(record)
    assert record.getMessage() == '127.0.0.1:50000 - "GET /api/jobs/1/events?token=***&x=1 HTTP/1.1" 200'


def test_serve_guards_the_app_with_the_given_token_and_masks_its_access_log(home, monkeypatch, capsys):
    served = []
    monkeypatch.setenv("WEQUANT_TOKEN", TOKEN)
    monkeypatch.setattr(server.uvicorn.Server, "run", lambda self: served.append(self.config.app))
    monkeypatch.setattr(logging.getLogger("uvicorn.access"), "filters", [])
    server.run_server(server.Context(home), "127.0.0.1", PORT)
    [app] = served
    assert isinstance(app, Guard) and app.token == TOKEN.encode() and TOKEN in capsys.readouterr().err
    assert any(isinstance(f, MaskToken) for f in logging.getLogger("uvicorn.access").filters)
    assert json.loads(TestClient(app, base_url=f"http://localhost:{PORT}").get("/api/token").text) == {"token": TOKEN}
