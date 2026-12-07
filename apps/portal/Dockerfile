# GFP portal container — Caddy + static（公開サイト gfp.works のトップと /docs）
#
# build は apps/portal だけを context にする（アプリ側のファイルは見えない）:
#   podman build --platform linux/amd64 -t gfp-portal:<rev> apps/portal
# 配備用の image と受け渡しの archive は `mise run portal-image` で作る。
#
# 公開サイト（Portal）とアプリ（App）は別物として扱う。Portal は apps/portal だけで成り立ち、3D モデル・
# theme の script・tokens.css はすべて public/ に置く。build では何も取りに行かない（RUN なし = 配布先と違う
# CPU の機械でも emulation なしで組める）。他のコンテナが配るパスにも依存させない。portal.test.ts が固定している
# （2026-11-11 に gfp-web を止めたとき、トップの 3D モデルが gfp-web の /viewer/* を指していて出なくなった）。
#
# tokens.css は @chronista-club/creo-ui（bun.lock の版）の dist と同じ内容を public/assets/ に置く。
# 版を上げるときは package.json / bun.lock を更新して dist/tokens.css を写す（ずれはテストが止める）。
FROM caddy:2-alpine
COPY public /srv
COPY Caddyfile /etc/caddy/Caddyfile
