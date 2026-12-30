# Clean shutdown with a stop file

```sh
mkdir -p /tmp/svc
ravum-lang run examples/stop-file -- /tmp/svc &
echo hello > /tmp/svc/request.tmp && mv /tmp/svc/request.tmp /tmp/svc/request
while [ -e /tmp/svc/request ]; do sleep 0.1; done   # saved
touch /tmp/svc/stop
```

The service appends each `request` to `store`, replaced with
`fs::write_atomic`. When `stop` appears, it finishes the request in progress,
saves it, removes `stop` and exits with code 0.

A `stop` file already there at start is obeyed: the service removes it and
exits at once, without taking a request. A pending `request` stays for the next
start.

## What this does not do

- **No signal is handled.** `SIGTERM`, `SIGINT` and Ctrl-C kill the process at
  once, in the middle of the request in progress. The `request` file stays on
  disk and is processed again at the next start, a second time if `store` had
  already been saved. A supervisor has to create `stop`, wait for the exit,
  and only then signal (with systemd: `ExecStop=` plus a wait, since the
  default is `SIGTERM`). Signals come after 0.1 (DEC-1230-2).
- `stop` is not seen while a request is running, or while a blocking call
  waits (`net::accept`, `io::read_line`): a network service needs a bounded
  wait, such as `task::timeout` around `net::accept_async`.
- A kill between the save and the removal of `request` processes that request
  again at the next start.
- The client must publish `request` by renaming a complete file, and wait until
  it is gone before the next one.
