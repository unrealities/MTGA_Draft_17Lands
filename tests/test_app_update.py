import os
import sys
import json
import pytest
from unittest.mock import patch, MagicMock
from src.app_update import AppUpdate
from src.constants import OLD_APPLICATION_VERSION
from src.constants import BASE_DIR


def _assets(code):
    """The files of a release, in the order GitHub lists them."""
    return [
        {"name": name, "browser_download_url": f"https://mock.url/{name}"}
        for name in (
            f"MTGA_Draft_Tool_Linux_{code}.tar.gz",
            f"MTGA_Draft_Tool_macOS_{code}.zip",
            f"MTGA_Draft_Tool_V{code}.exe",
        )
    ]


def _retrieve(release):
    with patch("src.app_update.urllib.request.urlopen") as urlopen:
        response = urlopen.return_value.__enter__.return_value
        response.read.return_value = json.dumps(release).encode("utf-8")
        return AppUpdate().retrieve_file_version()


@pytest.fixture
def app_update():
    return AppUpdate()


@pytest.fixture
def invalid_search_location():
    return "http://invalid_location"


@pytest.fixture
def valid_search_location_old():
    return (
        "https://api.github.com/repos/unrealities/MTGA_Draft_17Lands/releases/163580064"
    )


@pytest.fixture
def valid_search_location_latest():
    return "https://api.github.com/repos/unrealities/MTGA_Draft_17Lands/releases/latest"


@patch("src.app_update.urllib.request.urlopen")
def test_retrieve_file_version_latest_success(
    mock_urlopen, app_update, valid_search_location_latest
):
    mock_response = MagicMock()
    mock_response.read.return_value = json.dumps(
        {
            "tag_name": "v4.07",
            "assets": _assets("0407"),
        }
    ).encode("utf-8")
    mock_response.__enter__.return_value = mock_response
    mock_urlopen.return_value = mock_response

    version, file_location = app_update.retrieve_file_version(
        valid_search_location_latest
    )
    assert isinstance(version, str) and isinstance(float(version), float)
    assert isinstance(file_location, str)
    assert len(file_location) != 0


@patch("src.app_update.urllib.request.urlopen")
def test_retrieve_file_version_old_success(
    mock_urlopen, app_update, valid_search_location_old
):
    mock_response = MagicMock()
    mock_response.read.return_value = json.dumps(
        {
            "tag_name": f"v{OLD_APPLICATION_VERSION}",
            "assets": [
                {
                    "browser_download_url": "https://mock.url/old.zip",
                    "name": "MTGA_Draft_Tool_old.zip",
                }
            ],
        }
    ).encode("utf-8")
    mock_response.__enter__.return_value = mock_response
    mock_urlopen.return_value = mock_response

    version, file_location = app_update.retrieve_file_version(valid_search_location_old)
    assert version == OLD_APPLICATION_VERSION


@patch("src.app_update.urllib.request.urlopen")
def test_retrieve_file_version_failure(
    mock_urlopen, app_update, invalid_search_location
):
    mock_urlopen.side_effect = Exception("Network Error")

    version, file_location = app_update.retrieve_file_version(invalid_search_location)
    assert version == ""
    assert file_location == ""


@pytest.mark.parametrize(
    "tag, expected",
    [
        ("MTGA_Draft_Tool_V0438", "4.38"),
        ("MTGA_Draft_Tool_V0440", "4.4"),
        ("MTGA_Draft_Tool_V0500", "5.0"),
        ("v4.07", "4.07"),
        ("nightly", ""),
    ],
)
def test_version_comes_from_the_release_tag(tag, expected):
    # The files carry another number, which must not be used
    assert _retrieve({"tag_name": tag, "assets": _assets("0101")})[0] == expected


def test_release_after_4_39_counts_as_newer():
    """V0440 is written "4.4", which only compares correctly as a decimal."""
    version, _ = _retrieve(
        {"tag_name": "MTGA_Draft_Tool_V0440", "assets": _assets("0440")}
    )
    assert float(version) > float("4.39")


@pytest.mark.parametrize(
    "platform, expected",
    [
        ("win32", "MTGA_Draft_Tool_V0438.exe"),
        ("darwin", "MTGA_Draft_Tool_macOS_0438.zip"),
        ("linux", "MTGA_Draft_Tool_Linux_0438.tar.gz"),
    ],
)
@pytest.mark.parametrize("reverse", [False, True])
def test_download_matches_the_system(platform, expected, reverse):
    assets = _assets("0438")
    if reverse:
        assets.reverse()
    with patch("src.app_update.sys.platform", platform):
        _, url = _retrieve({"tag_name": "MTGA_Draft_Tool_V0438", "assets": assets})
    assert url == f"https://mock.url/{expected}"


def test_no_download_for_this_system_still_reports_the_version():
    with patch("src.app_update.sys.platform", "linux"):
        result = _retrieve(
            {"tag_name": "MTGA_Draft_Tool_V0438", "assets": _assets("0438")[1:]}
        )
    assert result == ("4.38", "")


def test_release_without_files_is_not_reported():
    assert _retrieve({"tag_name": "MTGA_Draft_Tool_V0438", "assets": []}) == ("", "")


# =====================================================================
# LIVE API VERIFICATION (Runs only on Master/Main)
# =====================================================================


@pytest.mark.skipif(
    os.environ.get("GITHUB_REF") not in ["refs/heads/master", "refs/heads/main"],
    reason="Live API tests only run on master/main to preserve rate limits.",
)
def test_live_github_api_verification(app_update, valid_search_location_latest):
    """
    True verification test. Hits the live GitHub API to ensure the payload
    schema hasn't unexpectedly changed.
    """
    import urllib.request
    from urllib.error import HTTPError

    req = urllib.request.Request(
        valid_search_location_latest, headers={"User-Agent": "MTGA-Draft-Tool-Test"}
    )

    # Use GitHub Actions token if available to heavily boost rate limits
    if "GITHUB_TOKEN" in os.environ:
        req.add_header("Authorization", f"Bearer {os.environ['GITHUB_TOKEN']}")

    try:
        with urllib.request.urlopen(req, timeout=5) as response:
            data = json.loads(response.read())
    except HTTPError as e:
        if e.code in (403, 429):
            pytest.skip(
                f"GitHub API Rate Limit exceeded (HTTP {e.code}). Gracefully skipping live test."
            )
        pytest.fail(f"Live API request failed: HTTP {e.code}")
    except Exception as e:
        pytest.fail(f"Live API request failed unexpectedly: {e}")

    # If we successfully grabbed the live data, push it through the processor
    app_update._AppUpdate__process_file_version(data)

    # If these asserts fail, GitHub changed their API schema and broke the app updater
    assert app_update.version != "", "Live API schema changed! Could not parse version."
    assert app_update.file_location != "", (
        "Live API schema changed! Could not parse download URL."
    )
    assert isinstance(float(app_update.version), float)


def test_certificates_load_with_the_first_request():
    """The app creates AppUpdate on the Tk thread, where loading them would block."""
    with patch("src.app_update.ssl.create_default_context") as create_context:
        update = AppUpdate()
        create_context.assert_not_called()

        with patch("src.app_update.urllib.request.urlopen") as urlopen:
            update.retrieve_file_version()

    create_context.assert_called_once()
    assert urlopen.call_args.kwargs["context"] is create_context.return_value
