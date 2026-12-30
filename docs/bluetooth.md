# Bluetooth LE and the case pop-up

Headphones that aren't connected announce their battery over Bluetooth Low
Energy (LE). With LE on, PodStudio shows the pop-up as soon as you open the case
nearby. Without it, the pop-up appears once the headphones connect.

Some guides for AirPods on Linux tell you to add this to
`/etc/bluetooth/main.conf`, which turns LE off:

```ini
ControllerMode = bredr
```

Without LE, the case can only tell its battery while the headphones are connected here with an
earbud still inside, so the level you see can be old: PodStudio shows it as `~11%` with how long ago it was read, and a button to turn LE on.
The button asks for your password, changes that line to `dual` and restarts Bluetooth. Your
devices disconnect for a moment and stay paired. By hand:

```sh
sudo sed -i 's/^ControllerMode *= *bredr/ControllerMode = dual/' /etc/bluetooth/main.conf
sudo systemctl restart bluetooth
```

If new AirPods refuse to pair afterwards, set it to `bredr` while you pair them,
then go back to `dual`.

With both earbuds in your ears, opening the empty case shows nothing: it reports
its battery through an earbud that's inside.

## Exact levels, and only yours

The first time your headphones connect, PodStudio asks them for the keys to their broadcasts.
From then on it reads exact percentages instead of steps of 10%, and ignores other people's
headphones of the same model. [How it works](protocol.md#broadcasts).

It also connects them when you put them on near the computer, unless a phone or another device
is using them. You can turn that off in Settings.
Broadcasts aren't signed, so someone nearby could repeat a recorded one and make your computer
connect to your headphones; they can't connect anything of their own.

## What it costs

While your headphones aren't connected, the Bluetooth adapter listens by itself and PodStudio
sleeps. When yours show up, PodStudio looks closely for a few seconds, and in turns while they
stay near and free. If a phone is using them, it goes back to sleep.

This needs an adapter that can filter broadcasts. To see if yours does, look for
`controller-patterns` here:

```sh
busctl get-property org.bluez /org/bluez/hci0 org.bluez.AdvertisementMonitorManager1 SupportedFeatures
```

Without it, or in versions of BlueZ that only offer it with `Experimental = true`, PodStudio
looks in turns, 6 seconds out of every 9.
