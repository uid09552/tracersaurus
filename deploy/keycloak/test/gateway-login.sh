# shellcheck shell=bash
# Browser login through the gateway against Keycloak (ADR 0020), as a browser
# does it: the gateway redirects to Keycloak, the user posts the login form,
# Keycloak returns a code to the gateway's callback, and the gateway answers
# with its session cookie. Sourced by deploy/keycloak/test/run.sh and
# deploy/compose/test.sh.
#
#   gateway_login GATEWAY USER PASSWORD JAR   the session cookie ends up in JAR
gateway_login() {
  local gw="$1" user="$2" password="$3" jar="$4" auth page action back home
  auth="$(curl -sk -c "$jar" -b "$jar" -o /dev/null -w '%{redirect_url}' --max-time 20 "$gw/")"
  [ -n "$auth" ] || { echo "gateway_login: no redirect to the identity provider" >&2; return 1; }
  page="$(curl -s -c "$jar" -b "$jar" --max-time 20 "$auth")"
  action="$(sed -n 's/.*action="\([^"]*\)".*/\1/p' <<<"$page" | head -1 | sed 's/&amp;/\&/g')"
  if [ -z "$action" ]; then
    # Keycloak answers a bad request (unknown scope, redirect URI) with an error page: say which.
    echo "gateway_login: no login form at $auth" >&2
    echo "gateway_login: the page says: $(sed 's/<[^>]*>/ /g' <<<"$page" | tr -s ' \n\t' ' ' | cut -c1-300)" >&2
    return 1
  fi
  back="$(curl -s -c "$jar" -b "$jar" -o /dev/null -w '%{redirect_url}' --max-time 20 \
    --data-urlencode "username=$user" --data-urlencode "password=$password" "$action")"
  case "$back" in
    "$gw/auth/callback?"*) ;;
    *) echo "gateway_login: Keycloak did not return to the callback: $back" >&2; return 1 ;;
  esac
  home="$(curl -sk -c "$jar" -b "$jar" -o /dev/null -w '%{redirect_url}' --max-time 20 "$back")"
  [ "$home" = "$gw/" ] || { echo "gateway_login: the callback did not return to /: $home" >&2; return 1; }
  grep -q '__Host-tracersaurus' "$jar" || { echo "gateway_login: no session cookie" >&2; return 1; }
}
