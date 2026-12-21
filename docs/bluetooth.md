# Bluetooth LE and the case pop-up

Headphones that aren't connected announce their battery over Bluetooth Low
Energy (LE). With LE on, PodStudio shows the pop-up as soon as you open the case
nearby. Without it, the pop-up appears once the headphones connect.

Some guides for AirPods on Linux tell you to add this to
`/etc/bluetooth/main.conf`, which turns LE off:

```ini
ControllerMode = bredr
```

To turn LE back on, change it to `dual` and restart Bluetooth. Your devices
disconnect for a moment and stay paired.

```sh
sudo sed -i 's/^ControllerMode *= *bredr/ControllerMode = dual/' /etc/bluetooth/main.conf
sudo systemctl restart bluetooth
```

If new AirPods refuse to pair afterwards, set it to `bredr` while you pair them,
then go back to `dual`.

With both earbuds in your ears, opening the empty case shows nothing: it reports
its battery through an earbud that's inside.
