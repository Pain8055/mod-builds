# Phone-Only Setup Guide — Starling 0.9.2 (No PC Needed)

Your fork (`Pain8055/mod-builds`) is configured specifically for **Starling `0.9.2`** (`4dd63858a1eba1ab8d52d0f5d8912eeff2ea14ef`) with:
- Upstream `hotfix/4dd63858a1eba1ab8d52d0f5d8912eeff2ea14ef/tools/android_native_sdk.py` (fixes `0.9.2` native mod compilation!)
- Upstream `store.py`, `mod.yml`, `catalog.yml`, `clean.yml`, and `worker/` fixes
- `worker/wrangler.toml` configured with `REPO = "Pain8055/mod-builds"`
- `versions.json` pinned to `"0.9.2": "4dd63858a1eba1ab8d52d0f5d8912eeff2ea14ef"`
- `.github/workflows/deploy-worker.yml` so you can deploy the Cloudflare Worker straight from GitHub Actions on your phone!

## Finish Cloudflare Connection (3 Secrets, Phone Browser Only)

1. **Create a free GitHub fine-grained token**
   - **GitHub → Settings → Developer settings → Personal access tokens → Fine-grained tokens → Generate new token**.
   - **Repository access:** **Only select repositories → `Pain8055/mod-builds`**.
   - **Repository permissions:** **Actions: `Read and write`** and **Contents: `Read and write`**.
   - Copy the token.

2. **Get your free Cloudflare API token & Account ID**
   - Sign in at `dash.cloudflare.com` (free plan).
   - Copy your **Account ID** from **Workers & Pages**.
   - Go to **My Profile → API Tokens → Create Token → Edit Cloudflare Workers** template → copy the token.

3. **Add 3 secrets on GitHub**
   - Open `https://github.com/Pain8055/mod-builds/settings/secrets/actions`
   - Add:
     - `CLOUDFLARE_API_TOKEN` → your Cloudflare token
     - `CLOUDFLARE_ACCOUNT_ID` → your Cloudflare Account ID
     - `WORKER_GITHUB_TOKEN` → your fine-grained GitHub token from Step 1

4. **Deploy Worker & Connect Starling 0.9.2**
   - Open **Actions → deploy-worker → Run workflow**.
   - Open the finished run log and copy the printed `https://mod-builds.<your-name>.workers.dev` URL.
   - In **Starling 0.9.2 (Android)** → **Options → Mods → Build server...**, paste that `https://...workers.dev` URL.

## Note About the `store-base` Cache
- The `store-base` workflow builds the `0.9.2` (`4dd63858a1eba1ab8d52d0f5d8912eeff2ea14ef`, `arm64-v8a`, `fast`) base cache on GitHub's free runners (~20–45 min).
- GitHub removes unused caches after 7 idle days; if a build fails with "lost the job", just re-run **Actions → store-base → Run workflow** with `build = 4dd63858a1eba1ab8d52d0f5d8912eeff2ea14ef`, `abi = arm64-v8a`, `profile = fast`.
