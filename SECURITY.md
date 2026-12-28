# Security and privacy

## Report a vulnerability privately

Use [GitHub private vulnerability reporting](https://github.com/Astricx-Technologies/AirEdit/security/advisories/new) or contact [Astricx](mailto:astricx@astricx.com?subject=AirEdit%20security%20report) if the form is unavailable. Avoid posting sensitive details to public issues or pull requests.

Include the version, operating system, architecture, affected action, expected behavior and a minimal example made with synthetic files. Remove credentials, private paths, customer data and session files.

## Local data

Ordinary tabs can store recovery data locally. Scratchpads, previous file versions, saved snippets, folder edit history, search results and recorded macros may contain readable text. Use **New Private Tab** for a temporary draft. It skips session recovery and is excluded from Search Everywhere. A saved copy is an ordinary file. Private tabs cannot control system clipboard history, backups or other applications.

Daily update checks are on by default. Turn them off in **Settings → Advanced → Check daily for updates**. Downloads and installation are manual. An update check requests the public release feed from astricx.com. It sends no document contents or device identifier. The browser opens separately when you choose to view release details or downloads.

Run Git and language tools only for projects you trust. An external language server receives text from the active document. Check the release notes for platform signing status and compare the downloaded file against the published checksums.
