# Cloud artwork register

Reviewed 2026-12-22. Versions are the unnumbered live editions on that date unless specified. Links identify the maker and scope. Product names identify systems only. No sponsorship or affiliation is implied.

1. Bundle with notices. Only Kubernetes resource pictograms qualify.
2. No bundling. Check eligibility and terms before a user requests an official set. Do not automate acceptance. An unclear licence is not permission.
3. No supplied artwork or automatic retrieval. Names only.

| Set and terms | Exact language | Category and scope |
|---|---|---|
| [Kubernetes resources](https://github.com/kubernetes/community/blob/b7bb7d7c98dbdd362c4c4a631c1c1046ff404617/icons/README.md#license) | The Kubernetes Icons Set is licensed under a choice of either Apache-2.0 or CC-BY-4.0 (Creative Commons Attribution 4.0 International). | 1. Apache-2.0, preserve licence. The Kubernetes logo is a registered trademark of The Linux Foundation. Exclude the trademark logo. |
| [AWS](https://aws.amazon.com/architecture/icons/) | We allow customers and partners to use these toolkits and assets to create architecture diagrams. | 2. Customers and partners only. |
| [Azure](https://learn.microsoft.com/en-us/azure/architecture/icons/) | Microsoft permits the use of these icons in architectural diagrams, training materials, or documentation. | 2. User must review and accept at source. Preserve orientation, colors and proportions. |
| [Microsoft 365](https://learn.microsoft.com/en-us/previous-versions/microsoft-365/solutions/architecture-icons-templates) | Microsoft permits the use of these icons in architectural diagrams, training materials, or documentation. | 2. Archived guidance, recheck before use. |
| [Google Cloud](https://cloud.google.com/icons) | Here you can find the Google Cloud product icons you need for your diagrams, technical documentation, and more. | 2. 2025 system and legacy console sets. Follow the product guide. |
| [OCI](https://docs.oracle.com/en-us/iaas/Content/General/Reference/graphicsfordiagrams.htm) | Use these assets to draw custom architecture diagrams for your OCI implementation. | 2. OCI toolkit only, exclude [corporate logos](https://www.oracle.com/legal/logos/). |
| [Cisco](https://www.cisco.com/c/en/us/about/brand-center/network-topology-icons.html) | You may use them freely, but you may not alter them. | 2. Unmodified topology icons only. |
| [Cloudflare](https://www.cloudflare.com/trademark/) | Use of the Cloudflare logos (other than the use of Web Badges described below) requires our written permission. | 3. No separate grant found for reference architecture graphics. |
| [Alibaba Cloud](https://www.alibabacloud.com/help/en/legal/latest/alibaba-cloud-international-website-terms-of-use-alibaba-cloud-international-website-terms-of-use) | The unauthorized copying, modification, use or publication of these marks is strictly prohibited. | 3. Section 7.1. No separate toolkit grant found. |
| [DigitalOcean](https://www.digitalocean.com/legal/trademark-usage-guidelines) | Don’t use DigitalOcean’s logos or designs without our express written permission or except as authorized under these Guidelines. | 3 for marks. DigitalOcean and all related logos are trademarks of DigitalOcean, LLC or its affiliates. |
| [DigitalOcean diagram kit](https://www.digitalocean.com/community/questions/don-t-digital-ocean-have-an-icon-in-draw-io) | You can use the icons from that presentation. | 2, uncertain. Community answer about [kit](https://do.co/diagram-kit), no redistribution licence or override of trademark rules verified. |
| [Python](https://www.python.org/psf/trademarks/) | In those cases, you may use the word "Python" or the unaltered logos to indicate this, without our prior approval. | 2. Only accurate language use, inclusion or compatibility. |
| [GitHub](https://brand.github.com/foundations/logo) | Use a permitted GitHub logo to inform others that your project integrates with GitHub. | 2. Actual integrations only. |
| [PostgreSQL](https://www.postgresql.org/about/policies/trademarks/) | For pretty much any use not discussed above, you must contact us for permission before you use our marks. | 3. Slonik alongside other logos excluded. |
| [Reddit](https://www.redditinc.com/brand) | Shorthand for Reddit itself, the Reddit icon should appear on all marketing and communications about Reddit. | 2, unclear. No general diagram or software redistribution grant verified. |

No standalone file licence authorizing redistribution was verified for the product marks above. A third-party licence on a tracing would not remove trademark conditions. No required notice identified for included art beyond the Kubernetes licence.

## Index contract

Each Icon carries a set id, stable id, English and Arabic names, keywords, default CSS pixel size, draw.io aliases and insertion style, and light and optional dark Artwork. Index lookup does no I/O. The registry admits runtime sets with shared bytes or file paths. First preview checks the current file and reads at most 256 KiB plus one byte. The registry retains the 24 most recently used variants and drops removed sets immediately. If no dark variant exists, keep the original artwork unchanged on every background. Viewers never download artwork.

C1 adds zero artwork bytes and no dependencies. No installer delta has been measured.

C2 includes the 31 original unlabeled resource SVGs from the pinned community revision above under [Apache 2.0](../assets/kubernetes/LICENSE). The source checkout totals 212,846 SVG bytes with Windows line endings. No trademark logo is included.

### Offline set handling

Rosoom reads ZIP members in memory and sorts paths before matching product names. It accepts up to 20,000 entries and 16 MiB of expanded artwork. Individual SVGs are limited to 256 KiB. SVGs with masks, clipping, markers, patterns or style sheets are skipped because the viewer cannot reproduce them faithfully. A missing product keeps its service name and Rosoom sign. The panel can distinguish missing products with Library::missing_label and count unsupported matches with Library::unsupported.

The first installation pins the archive fingerprint locally. An update needs explicit review of the previous fingerprint. The installer verifies both staged files before publishing them and restores the previous pair on a failed swap. If an interrupted filesystem operation leaves backups in the installation directory, keep them for recovery.
