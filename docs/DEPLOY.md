# Deploying musisearch for free

A setup that costs $0 a month:

```
browser ──► Vercel (static web/dist)                      https://musisearch.vercel.app
   │
   └──────► Caddy (HTTPS, Let's Encrypt) on an Oracle VM   https://musisearch.duckdns.org
              └──► musisearch-server on 127.0.0.1:8080
                     ├─ /srv/musisearch/data/corpus/       (~70k .mxl + .meta.json, 1.2 GB)
                     └─ /srv/musisearch/data/index.msidx   (~3 GB snapshot)
```

Two corpora are supported (step 1):

| Corpus | Songs | Snapshot | RAM steady / peak at load | Index build peak |
|---|---|---|---|---|
| All instruments (`--all-instruments`) | ~70k | ~3 GB | ~4.1 GB / ~7.3 GB (load ~16 s) | ~15 GB |
| Solo piano (default) | ~16k | ~650 MB | ~1 GB / ~1.6 GB (load ~4 s) | ~3.3 GB |

If the snapshot is missing or stale the server rebuilds the index from the corpus instead and rewrites the snapshot. For the all-instruments corpus that needs ~15 GB, more than the 12 GB VM, so **build the all-instruments snapshot on a bigger machine (option B)** and keep it in sync with the corpus.

Deployment files are in [`deploy/`](../deploy):

| File | Purpose |
|---|---|
| `setup-oracle.sh` | Idempotent bootstrap for a fresh Ubuntu VM: packages, Rust, Caddy, firewall, user, build, service |
| `musisearch.service` | systemd unit (non-root, hardened, `Restart=always`) |
| `musisearch.env.example` | Config, installed to `/etc/musisearch.env` |
| `Caddyfile` | HTTPS reverse proxy, installed to `/etc/caddy/Caddyfile` |
| `Dockerfile` | Optional container image (amd64/arm64), build context = repo root |

Server configuration (flag / env):

| Flag | Env | Notes |
|---|---|---|
| `--corpus DIR` | `MUSISEARCH_CORPUS` | Score files + sidecars |
| `--index-file FILE` | `MUSISEARCH_INDEX_FILE` | Snapshot from `musisearch build-index` |
| `--host H` | `MUSISEARCH_HOST` | `127.0.0.1` behind Caddy |
| `--port P` | `MUSISEARCH_PORT` | `8080` |
| `--allow-origin O` (repeatable) | `MUSISEARCH_ALLOWED_ORIGINS` (comma-separated) | CORS allow-list |
| `--rate-limit N` | `MUSISEARCH_RATE_LIMIT` | Requests per IP per minute, default 60 |
| `--trust-proxy` | `MUSISEARCH_TRUST_PROXY=1` | Use `X-Forwarded-For` (only behind Caddy) |

---

## 1. Build the corpus and snapshot

The corpus and snapshot live **outside the repo**. Never commit them (`*.msidx` is already in `.gitignore`).

For the **solo piano** corpus the simplest path is building everything **on the VM** after step 2 (option A). For the **all-instruments** corpus, build the snapshot on a machine with 16 GB+ RAM and copy it over (option B); the VM can still run the import itself if you prefer, but not `build-index`.

### Option A: build on the VM (recommended)

Run this after `setup-oracle.sh` (step 2), which installs the `musisearch` CLI in `/usr/local/bin`. Log out and back in once after setup so your user picks up the `musisearch` group and can write to `/srv/musisearch/data`.

```sh
mkdir -p ~/pdmx && cd ~/pdmx
# PDMX on Zenodo: https://zenodo.org/records/15571083 (~215 MiB + ~1.8 GiB)
curl -L -o PDMX.csv   'https://zenodo.org/records/15571083/files/PDMX.csv?download=1'
curl -L -o mxl.tar.gz 'https://zenodo.org/records/15571083/files/mxl.tar.gz?download=1'
tar -xzf mxl.tar.gz

# Keep no-license-conflict scores from PDMX's deduplicated subset, then one arrangement per
# song (melody fingerprint + title; the most popular arrangement wins, merges are listed in
# corpus/dedup-report.tsv). Default: 1–2 track solo piano only. Add --all-instruments for
# every instrumentation (~70k songs). Same filesystem as ~/pdmx, so files are hard-linked.
musisearch import-pdmx --csv ~/pdmx/PDMX.csv --mxl-root ~/pdmx/mxl \
  --out /srv/musisearch/data/corpus

# Build the snapshot (solo piano: ~650 MB, ~3.3 GB RAM while building).
musisearch --corpus /srv/musisearch/data/corpus build-index \
  --out /srv/musisearch/data/index.msidx

sudo chown -R musisearch:musisearch /srv/musisearch/data
sudo systemctl restart musisearch
```

For a quick first deploy add `--limit 1000` to `import-pdmx`. Once the corpus is built you can delete `mxl.tar.gz`. Keep `~/pdmx/mxl`, though: the corpus files are hard links into it, so deleting it frees no space anyway.

### Option B: copy from your laptop

Build locally (see the README's *Using PDMX* section), then copy both pieces. The snapshot records the corpus' file count, total size and **newest mtime**, so the copy must **preserve modification times**, or the server will treat the snapshot as stale and rebuild. `tar` and `rsync -a` preserve them; plain `scp` without `-p` does not.

```sh
# on your laptop, from the folder that contains the corpus (e.g. pdmx-all-v1/) and index.msidx
tar -cf - pdmx-all-v1 | ssh ubuntu@<VM_IP> 'tar -xf - -C /srv/musisearch/data && mv /srv/musisearch/data/pdmx-all-v1 /srv/musisearch/data/corpus'
scp -p index.msidx ubuntu@<VM_IP>:/srv/musisearch/data/index.msidx
# then on the VM
sudo chown -R musisearch:musisearch /srv/musisearch/data && sudo systemctl restart musisearch
```

The snapshot format is architecture-independent, so an x86 laptop snapshot works on the ARM VM. It must have been built by the same engine version as the server, though. If in doubt, run `build-index` on the VM.

---

## 2. Oracle Cloud VM

**Account.** Sign up at <https://signup.oraclecloud.com>. A credit or debit card is required for identity verification. Always Free resources aren't charged.

- **Pick your home region carefully.** It can't be changed later, and Always Free Ampere (A1) instances can only be created there. Popular regions are often "out of capacity" for A1. A nearby, less busy region is a reasonable choice. Latency barely matters for this app.
- **Allowance.** Always Free A1 was 4 OCPU / 24 GB RAM in total. It was reportedly reduced to **2 OCPU / 12 GB** in mid-2026. Either is far more than musisearch needs. Check the current Always Free page for your account.
- **Idle reclamation.** Oracle may reclaim Always Free instances that sit almost completely idle for 7 days (very low CPU, network and memory use). Upgrading the account to Pay As You Go removes this and also makes A1 capacity much easier to get. Always Free resources stay free, but set a budget alert (Billing → Budgets) if you do it.

**Create the instance** (Compute → Instances → Create instance):

1. **Image:** Canonical Ubuntu 24.04 (the aarch64 build is picked automatically for A1).
2. **Shape:** Change shape → Ampere → `VM.Standard.A1.Flex`, **2 OCPU / 12 GB** (or 1 OCPU / 6 GB if capacity is tight; that's still enough).
3. **Networking:** create a new VCN with a public subnet and **assign a public IPv4 address**.
4. **SSH keys:** upload your public key (`~/.ssh/id_ed25519.pub`) or download the generated one.
5. **Boot volume:** the default ~47 GB is enough. 100 GB gives room for PDMX downloads (Always Free includes 200 GB of block storage in total).

If you see **"Out of capacity for shape VM.Standard.A1.Flex"**: try each availability domain in the dropdown, try a smaller shape, and retry at different times of day. Capacity frees up over hours or days. Pay As You Go accounts get A1 far more reliably.

**Open ports 80 and 443 (two places!)**

1. **OCI security list** (cloud firewall): Networking → Virtual cloud networks → your VCN → Subnets → public subnet → Security → Default security list → *Add ingress rules*. Add two rules with source CIDR `0.0.0.0/0`, IP protocol TCP, and destination ports `80` and `443`.
2. **Ubuntu iptables** (OS firewall): Oracle's Ubuntu images ship iptables rules that **REJECT everything except SSH**, even after you open the security list. This is the classic gotcha. `setup-oracle.sh` inserts ACCEPT rules for 80/443 before the REJECT rule and saves them with `netfilter-persistent`. Don't use `ufw` on these images, because it conflicts with the existing rules.

**Bootstrap:**

```sh
ssh ubuntu@<VM_IP>
curl -fsSLO https://raw.githubusercontent.com/aryanjverma/musisearch/main/deploy/setup-oracle.sh
# Set API_DOMAIN once DNS points at the VM (step 3); set BRANCH if you deploy a branch other than main
sudo API_DOMAIN=musisearch.duckdns.org bash setup-oracle.sh
```

The script installs build tools, rustup, Caddy and iptables-persistent. It opens 80/443, creates the `musisearch` system user and `/srv/musisearch/data`, clones the repo to `~/musisearch`, builds `musisearch-server` and `musisearch` in release mode into `/usr/local/bin`, installs `/etc/musisearch.env` (only if missing) and the systemd unit, and starts the service once a corpus exists. Re-running it is safe.

Then do step 1 (data), edit the config, and start the service:

```sh
sudo nano /etc/musisearch.env          # set MUSISEARCH_ALLOWED_ORIGINS (step 5)
sudo systemctl restart musisearch
journalctl -u musisearch -f            # wait for "listening on http://127.0.0.1:8080"
curl -s localhost:8080/api/health
```

---

## 3. Domain + HTTPS with Caddy

Caddy needs a hostname that resolves to the VM's public IP. Free options:

- **DuckDNS** (recommended): sign in at <https://www.duckdns.org>, create `yourname.duckdns.org`, and set its IP to the VM's public IP. It's free and needs no renewal.
- **sslip.io**: `129-146-12-34.sslip.io` resolves to `129.146.12.34` with no sign-up. It works with Let's Encrypt, but it's shared with everyone, so certificate rate limits can occasionally bite. Fall back to DuckDNS if issuance fails.
- **Your own domain** via the [GitHub Student Developer Pack](https://education.github.com/pack). Offers change (it has included a free year of a `.me` or similar domain from a registrar partner), so check what's current. Add an `A` record `api` → VM IP. With DNS on Cloudflare you can also put the web app on the same domain (step 4).

Point DNS at the VM, wait until `nslookup yourname.duckdns.org` returns its IP, then:

```sh
sudo sed 's/^api\.example\.com /yourname.duckdns.org /' ~/musisearch/deploy/Caddyfile | sudo tee /etc/caddy/Caddyfile >/dev/null
sudo caddy validate --config /etc/caddy/Caddyfile
sudo systemctl reload caddy
curl -s https://yourname.duckdns.org/api/health
```

(`setup-oracle.sh` does the same when run with `API_DOMAIN=...`.) Caddy obtains and renews the certificate automatically and redirects HTTP to HTTPS. Logs: `journalctl -u caddy -f`.

---

## 4. Web app on Vercel (recommended)

`web/vercel.json` already sets the framework (Vite), build command, output directory and caching/security headers.

**From the dashboard (auto-deploys on every push):**

1. <https://vercel.com/new> → sign in with GitHub (the free Hobby plan is enough) → import `musisearch`.
2. Set **Root Directory** to `web`. Everything else is read from `vercel.json`.
3. Under **Environment Variables** add `VITE_API_BASE` = `https://yourname.duckdns.org` (no trailing slash).
4. If you deploy a branch other than `main`, set it under *Settings → Git → Production Branch*.
5. Deploy. The site is at `https://<project>.vercel.app`.

**From your laptop (no Git integration needed):**

```sh
cd web
npx vercel login                       # once, opens the browser
npx vercel link                        # create/link the project; root is this folder
npx vercel env add VITE_API_BASE production   # paste https://yourname.duckdns.org
npx vercel --prod
```

`VITE_API_BASE` is baked in at **build time**: after changing it, redeploy. Add the `*.vercel.app` URL (and any custom domain) to `MUSISEARCH_ALLOWED_ORIGINS` (step 5). Preview deployments get their own URLs and are blocked by CORS unless you add them.

## 4b. Alternative: Cloudflare Pages

1. Push the repo to GitHub (it already is).
2. Cloudflare dashboard → **Workers & Pages → Create → Pages → Connect to Git** and pick the repo.
3. Build settings:

   | Setting | Value |
   |---|---|
   | Production branch | `main` (or the branch you deploy) |
   | Framework preset | None (or Vite) |
   | Root directory | `web` |
   | Build command | `npm ci && npm run build` |
   | Build output directory | `dist` |
   | Environment variable | `VITE_API_BASE` = `https://yourname.duckdns.org` (no trailing slash) |
   | Environment variable | `NODE_VERSION` = `22` |

4. Save and deploy. The site is published at `https://<project>.pages.dev`. You can add a custom domain under *Custom domains*.

`VITE_API_BASE` is baked in at **build time**. After changing it, trigger a new deployment (Deployments → Retry, or push a commit).

---

## 5. Wire CORS

The browser calls the API from the Pages origin, so the server must allow it. In `/etc/musisearch.env`:

```sh
MUSISEARCH_ALLOWED_ORIGINS=https://musisearch.vercel.app,https://musisearch.example.com
```

Use the exact scheme and host, with no path and no trailing slash. List every origin you use (custom domain, `http://localhost:5173` only if you want local dev against production). Pages *preview* deployments get their own `https://<hash>.<project>.pages.dev` URLs and are blocked unless you add them (Vercel previews likewise). Then:

```sh
sudo systemctl restart musisearch
curl -sI -H 'Origin: https://musisearch.vercel.app' https://yourname.duckdns.org/api/health | grep -i access-control
```

---

## 6. Updating and redeploying

**API:**

```sh
ssh ubuntu@<VM_IP>
sudo bash ~/musisearch/deploy/setup-oracle.sh        # pull, rebuild, reinstall, restart
# if the engine's index format or parameters changed, rebuild the snapshot:
musisearch --corpus /srv/musisearch/data/corpus build-index --out /srv/musisearch/data/index.msidx
sudo systemctl restart musisearch
```

The server also detects a stale snapshot on startup and rebuilds it by itself (slower, ~2.4 GB RAM). Building with `build-index` first keeps downtime to a few seconds.

**Web:** push to the production branch. Cloudflare Pages rebuilds automatically.

**Docker instead of systemd (optional):** `deploy/Dockerfile` builds both binaries for amd64 or arm64:

```sh
docker build -f deploy/Dockerfile -t musisearch .
docker run -d --name musisearch --restart unless-stopped -p 127.0.0.1:8080:8080 \
  -v /srv/musisearch/data:/data \
  -e MUSISEARCH_ALLOWED_ORIGINS=https://musisearch.pages.dev -e MUSISEARCH_TRUST_PROXY=1 \
  musisearch
# snapshot built by the same image:
docker run --rm -v /srv/musisearch/data:/data musisearch musisearch --corpus /data/corpus build-index --out /data/index.msidx
```

The container runs as UID 10001, so `sudo chown -R 10001:10001 /srv/musisearch/data`. Caddy stays the same.

---

## 7. Licensing

The corpus is built from **PDMX** using the importer's filter, which keeps only scores in PDMX's *no license conflict* subset: public domain or CC0 MuseScore uploads. The PDMX dataset itself is distributed under CC BY 4.0, so credit it on the site or README:

> Phillip Long, Zachary Novack, Julian McAuley, Taylor Berg-Kirkpatrick. *PDMX: A Large-Scale Public Domain MusicXML Dataset for Symbolic Music Processing.* [arXiv:2409.10831](https://arxiv.org/abs/2409.10831), 2024. Data: [doi:10.5281/zenodo.15571083](https://doi.org/10.5281/zenodo.15571083).

If you add files from other sources, check each license before serving it. The server exposes original score files at `/api/songs/:id/file`.

---

## 8. Troubleshooting

**502 Bad Gateway from Caddy.** Caddy is up, but nothing answers on 127.0.0.1:8080.
- `systemctl status musisearch` and `journalctl -u musisearch -n 100`. The server may still be loading or rebuilding the index. Wait for `listening on`.
- Check `MUSISEARCH_HOST=127.0.0.1` and `MUSISEARCH_PORT=8080` match the Caddyfile.
- Is the data readable by the service user? `sudo -u musisearch ls /srv/musisearch/data/corpus | head`.

**Site unreachable, or HTTPS certificate never issued.**
- Both firewalls: OCI security list ingress for 80/443 **and** `sudo iptables -L INPUT -n --line-numbers`. The ACCEPT rules for 80/443 must come *before* the REJECT line.
- DNS: `nslookup yourname.duckdns.org` must return the VM's public IP.
- `journalctl -u caddy -n 100` shows the ACME errors.

**CORS error in the browser console** ("No 'Access-Control-Allow-Origin' header").
- The page's exact origin (look at the address bar) must be in `MUSISEARCH_ALLOWED_ORIGINS`. Restart the service after editing.
- If the request itself failed (502, timeout, rate-limited 429), the browser often reports it as a CORS error too. Check the Network tab status code.
- The built site calls `localhost:8080`: `VITE_API_BASE` was not set at build time. Set it in Pages and redeploy.

**Out of memory / restart loop.** `journalctl -u musisearch | grep -i -e oom -e killed`.
- A stale or mismatched snapshot makes the server rebuild (~3.3 GB solo piano, ~15 GB all instruments) on every start. Rebuild the snapshot with `build-index` (step 6).
- `MemoryMax=10G` in the unit caps the service (sized for the all-instruments corpus). Adjust it with `sudo systemctl edit musisearch`. For very small VMs (1 GB), add swap: `sudo fallocate -l 4G /swapfile && sudo chmod 600 /swapfile && sudo mkswap /swapfile && sudo swapon /swapfile` (add it to `/etc/fstab` to keep it).

**"Out of capacity" creating the A1 instance.** See step 2: try other availability domains, a smaller shape, later times, or a Pay As You Go upgrade.

**Snapshot rebuilds on every restart.** The corpus changed after the snapshot was built (file count, size or mtimes), or the copy didn't preserve mtimes. Rebuild it on the VM.

---

## Fallback hosting options

- **Azure for Students:** about $100 of credit, no card needed (verify with your utexas.edu email), renewable yearly while you're a student. A 4 GB VM (e.g. `B2s`, x86) runs this exact setup (`setup-oracle.sh` works on any Ubuntu) for a few months on the credit. In Azure the firewall is the NSG; there are no iptables REJECT rules.
- **Google Cloud Run:** deploy `deploy/Dockerfile` with 2 GiB memory and min instances 0, so it scales to zero and stays within the free tier for light use. The catch: the corpus and snapshot must be baked into the image or mounted (Cloud Storage FUSE), and every cold start loads the ~650 MB snapshot, so the first request after idle takes several seconds or more.
