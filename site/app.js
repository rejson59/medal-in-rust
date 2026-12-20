// Uzupełnia wersję i rozmiar instalatora z GitHub Releases API.
// Strona działa też bez sieci — wtedy zostają wartości zapisane w HTML.
(() => {
  const version = document.getElementById("version");
  const size = document.getElementById("size");
  const download = document.getElementById("download");
  if (!version || !size) return;

  const repo = "rejson59/medal-in-rust";
  fetch(`https://api.github.com/repos/${repo}/releases/latest`, {
    headers: { Accept: "application/vnd.github+json" },
  })
    .then((response) => (response.ok ? response.json() : null))
    .then((release) => {
      if (!release || !release.tag_name) return;
      version.textContent = `wersja ${release.tag_name.replace(/^v/, "")}`;
      const asset = (release.assets || []).find((item) =>
        item.name === "medal-desktop-setup.exe"
      );
      if (asset && asset.size) {
        const mb = (asset.size / (1024 * 1024)).toFixed(2).replace(".", ",");
        size.textContent = `instalator ${mb} MB`;
        if (download) download.href = asset.browser_download_url;
      }
    })
    .catch(() => {
      /* brak sieci albo limit API — zostają wartości domyślne */
    });
})();
