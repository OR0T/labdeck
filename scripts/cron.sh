# The crontab step of install.sh. Sourced, so it can be tested with a stand-in for crontab.

# add_cron_line LINE: keeps every other line and replaces only an earlier labdeck line.
add_cron_line() {
  local line="$1" crontab="${CRONTAB:-crontab}" current problem
  if ! current="$("$crontab" -l 2>&1)"; then
    # "no crontab for <user>" is the one failure that means "empty". Anything else could
    # hide lines that exist, and writing then would replace them all with ours.
    case "$current" in
      *"no crontab for"*) current="" ;;
      *) problem="$current"
         echo "could not read your crontab, so it was left alone: $problem" >&2
         echo "add this line yourself with 'crontab -e':" >&2
         echo "  $line" >&2
         return 1 ;;
    esac
  fi
  current="$(printf '%s\n' "$current" | grep -v 'labdeck supervise' || true)"
  { [ -z "$current" ] || printf '%s\n' "$current"; printf '%s\n' "$line"; } | "$crontab" -
}
