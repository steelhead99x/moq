//! Send a local WAV through an encrypted track on a loopback-only MoQ relay.
use std::{
	env, fs,
	io::{Read, Write},
	path::PathBuf,
	time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use moq_e2ee::{Credential, Epoch, broadcast, credential};
use moq_net::{Timescale, Timestamp, origin, track};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
	let Ok([url, root, input, output]) = <[String; 4]>::try_from(env::args().skip(1).collect::<Vec<_>>()) else {
		bail!("usage: hikd_voice <relay URL> <relay certificate> <input WAV> <output WAV>");
	};
	let relay: url::Url = url.parse()?;
	let loopback = match relay.host() {
		Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
		Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
		_ => false,
	};
	ensure!(
		relay.scheme() == "https"
			&& loopback
			&& relay.username().is_empty()
			&& relay.password().is_none()
			&& relay.query().is_none(),
		"this demo requires an HTTPS relay on a numeric loopback address"
	);
	ensure!(input != output, "use a different output file");
	const MAX_WAV_BYTES: u64 = 2 * 1024 * 1024;
	let input = fs::File::open(input)?;
	ensure!(input.metadata()?.is_file(), "expected a regular WAV file");
	let mut wav = Vec::new();
	input.take(MAX_WAV_BYTES + 1).read_to_end(&mut wav)?;
	ensure!(wav.len() as u64 <= MAX_WAV_BYTES, "limit the fixture to 2 MiB");
	ensure!(
		wav.starts_with(b"RIFF") && wav.get(8..12) == Some(b"WAVE"),
		"expected a WAV fixture"
	);
	let path = PathBuf::from(output);
	let received = tokio::time::timeout(Duration::from_secs(15), round_trip(relay, PathBuf::from(root), &wav))
		.await
		.context("encrypted round trip timed out")??;
	ensure!(wav == received, "the subscriber did not recover the original audio");
	fs::OpenOptions::new()
		.write(true)
		.create_new(true)
		.open(path)?
		.write_all(&received)?;
	println!("Recovered {} WAV bytes from a rind-encrypted MoQ track", received.len());
	Ok(())
}

async fn round_trip(relay: url::Url, root: PathBuf, wav: &[u8]) -> Result<Vec<u8>> {
	let mut secret = [0u8; 32];
	rind::rand::fill(&mut secret).map_err(|err| anyhow::anyhow!("could not generate demo key: {err}"))?;
	let credential = Credential::new(credential::Config {
		context: String::from("hikd-voice-loopback").into(),
		kid: 1,
		secret,
	})?;
	let generation = credential.produce();
	let path = credential.path("synthetic-voice")?;
	let publish = moq_tokio::origin::spawn();
	let subscribe = moq_tokio::origin::spawn();
	let options = origin::RouteOptions::hidden().with_identity(generation.epoch().identity(), 0);
	let route = publish.route(&path, options)?;
	let encrypted = broadcast::Producer::new(route.broadcast().clone(), generation);
	let mut track = encrypted
		.create_track("voice", track::Info::default().with_timescale(Timescale::MILLI))?
		.context("track already exists")?;
	route.announce()?;

	let mut connect = moq_tokio::connect::Config::default();
	connect.tls.root.push(root);
	connect.version = vec!["moq-lite-07-wip".parse().map_err(anyhow::Error::msg)?];
	let client = connect.init(Default::default())?;
	let publisher = client.clone().with_publisher(publish.consume()).connect(relay.clone());
	let subscriber = client.with_subscriber(subscribe.clone()).connect(relay);
	let (_publisher, _subscriber) = tokio::try_join!(publisher.established(), subscriber.established())?;

	let remote = subscribe
		.consume()
		.follow(&path, None)?
		.available()
		.await?
		.context("broadcast ended")?;
	let epoch = Epoch::of(&remote).context("relay did not preserve the publisher epoch")?;
	let encrypted = broadcast::Consumer::new(remote, credential.consume(epoch));
	let mut consumer = encrypted.subscribe("voice", track::Subscription::default())?.await?;
	let start = Timestamp::from_millis(1)?;
	let mut group = track.append_group(start)?;
	for (index, chunk) in wav.chunks(4096).enumerate() {
		let at = Timestamp::from_millis(index as u64 + 1)?;
		group.write_frame(at, chunk)?;
	}
	group.finish()?;
	let mut group = consumer.recv_group().await?.context("missing encrypted group")?;
	let mut received = Vec::with_capacity(wav.len());
	while let Some(frame) = group.read_frame().await? {
		received.extend_from_slice(&frame.plaintext);
	}
	Ok(received)
}
