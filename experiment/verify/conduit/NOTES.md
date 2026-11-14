conduit verification notes (witness replay)
app: mutoe/vue3-realworld-example-app (hash routing, built with VITE_API_HOST="") + gothinkster/golang-gin-realworld-example-app (sqlite), nginx on 127.0.0.1:4100 proxies /api.
sources cloned into ../../results/verify-conduit/src/{fe,be} (git clone --depth 1).
start: docker compose -p witness-conduit up -d --build   (run in this dir)
stop:  docker compose -p witness-conduit down
routes: signup, relogin, create, edit, comment; edit-wrong is the deliberately failing one; run-all.sh runs each twice.
