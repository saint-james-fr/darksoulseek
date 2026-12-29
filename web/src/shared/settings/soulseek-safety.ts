/** One answer, shown in Help and in the Soulseek section: during setup the router keeps every other page closed. */
export const SOULSEEK_SAFETY = {
  question: "Is Soulseek safe and legal?",
  paragraphs: [
    "Soulseek itself is legal, but most of what people share on it is copyrighted music. Downloading or sharing that without permission is copyright infringement in most countries. darksoulseek automates the search and the filing. It does not make a download lawful, so use your judgment.",
    "Buy the music you end up playing a lot, on Bandcamp or Beatport for example. It supports the artists, and you get a clean, properly tagged file.",
    "darksoulseek only downloads files with an audio extension, never an app or a zip claiming to be an album. If you also use another Soulseek client, be wary of anything that isn't audio.",
    "As on any peer-to-peer network, the people you connect with can see your IP address. Forwarding the Soulseek port also lets them reach the engine on your machine.",
  ],
} as const;
