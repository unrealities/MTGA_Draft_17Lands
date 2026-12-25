import json
import urllib.request
import ssl
import re
import sys
import certifi
from functools import cached_property
from typing import Tuple
from src.logger import create_logger

logger = create_logger()

UPDATE_LATEST_URL = (
    "https://api.github.com/repos/unrealities/MTGA_Draft_17Lands/releases/latest"
)


class AppUpdate:
    def __init__(self):
        self.version: str = ""
        self.file_location: str = ""

    @cached_property
    def context(self) -> ssl.SSLContext:
        """Loading the certificates is slow, so wait until a request needs them."""
        return ssl.create_default_context(cafile=certifi.where())

    def retrieve_file_version(
        self, search_location: str = UPDATE_LATEST_URL
    ) -> Tuple[str, str]:
        """Retrieve the file version with strict timeout to prevent hangs."""
        self.version = ""
        self.file_location = ""
        try:
            with urllib.request.urlopen(
                search_location, context=self.context, timeout=3
            ) as response:
                url_data = response.read()
                url_json = json.loads(url_data)
                self.__process_file_version(url_json)
        except Exception as error:
            logger.error(f"AppUpdate network error: {error}")
        return self.version, self.file_location

    def __process_file_version(self, release: dict) -> None:
        try:
            assets = release["assets"]
            if not assets:
                return
            self.version = self.__parse_version(release["tag_name"])
            self.file_location = self.__find_download(assets)
        except Exception as error:
            logger.error(f"Version parsing error: {error}")

    @staticmethod
    def __parse_version(tag_name: str) -> str:
        """Read "4.38" from a release tag such as MTGA_Draft_Tool_V0438 or v4.38."""
        # The digits are the version in hundredths, so V0440 is "4.4", the same
        # text bump_version.py writes to APPLICATION_VERSION.
        match = re.search(r"V(\d{3,})", tag_name, re.IGNORECASE)
        if match:
            return str(int(match.group(1)) / 100)
        match = re.search(r"\d+\.\d+", tag_name)
        if match:
            return match.group()
        raise ValueError(f"No version in release tag {tag_name!r}")

    @staticmethod
    def __find_download(assets: list) -> str:
        """Return the URL of the file built for this system, or "" without one."""
        for asset in assets:
            name = asset["name"].lower()
            if (
                (sys.platform == "win32" and name.endswith(".exe"))
                or (sys.platform == "darwin" and "macos" in name)
                or (sys.platform.startswith("linux") and "linux" in name)
            ):
                return asset["browser_download_url"]
        return ""
