# Encrypted voice loopback

Give the demo a synthetic WAV file up to 2 MiB. It starts a local relay, encrypts the WAV
over MoQ using the rind-backed experimental `moq-e2ee` profile, then saves the byte-for-byte
output recovered by the subscriber.

```sh
demo/hikd-voice/run.sh input.wav recovered.wav
```

The relay listens only on loopback. The publisher and subscriber are inside one test process,
which generates a fresh credential and authenticates the relay with a temporary TLS root.
The demo exercises the encrypted wire path. Remote key distribution, a browser playback
client, a live call, and publishing to a hosted relay require separate integration.
