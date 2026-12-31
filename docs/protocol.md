# Protocol and models

What PodStudio reads and writes, message by message. Much of this comes from the research of
[LibrePods](https://github.com/librepods-org/librepods).

## Messages

PodStudio speaks the Apple Accessory Protocol (AAP) over Bluetooth Classic L2CAP `PSM 0x1001`, and reads Apple Continuity BLE advertisements (`0x004C`, type `0x07`) without root:

| Transport | Opcode / ID | Function |
|---|---|---|
| **L2CAP `0x1001`** | `0x0001` / `0x004D` / `0x000F` | Session handshake, H1/H2 extended feature flags, notification subscription |
| **L2CAP `0x1001`** | `0x0004` | Real-time Left / Right / Case / Single battery levels & charging state (with closed-case `status=0x04` caching) |
| **L2CAP `0x1001`** | `0x0006` | Optical in-ear detection (auto-pause and resume) |
| **L2CAP `0x1001`** | `0x0009` | Settings: see [Settings](#settings) |
| **L2CAP `0x1001`** | `0x0017` | [Head tracking](#head-tracking), sent to OpenTrack over UDP (`127.0.0.1:4242`), and the [heart rate](#heart-rate) |
| **L2CAP `0x1001`** | `0x001A` | **On-chip device rename** (UTF-8 up to 64 bytes) |
| **L2CAP `0x1001`** | `0x001D` | Hardware model number (`A3064`), real firmware version, serial & device metadata |
| **L2CAP `0x1001`** | `0x004B` | Live Conversation Awareness voice activity alerts |
| **L2CAP `0x001F`** (ATT) | Handle `0x0018` | [Custom Transparency](#custom-transparency), for each ear |
| **L2CAP `0x1001`** | `0x0058` | **Microphone while in stereo** (H2 chip): start, stop, and audio in 30 ms packets |
| **L2CAP `0x1001`** | `0x0030` / `0x0031` | Ask for the keys to their broadcasts, and the answer |
| **L2CAP `0x1001`** | `0x000E`, `0x0010`, `0x0011`, `0x002E`, `0x0009` (`0x06`) | [Sharing](#sharing-with-an-iphone) the headphones with another device |
| **BLE `0x004C`** | Type `0x07` | Proximity Pairing broadcast (battery, in-ear flags, lid), see [Broadcasts](#broadcasts) |

## Settings

`04 00 04 00 09 00`, then which one, two values and two zeros. They report their own the same way
when they connect, though they don't answer a change, and PodStudio only shows the ones they
report. On and off are 1 and 2.

| | |
|---|---|
| `0D` | Noise control: 1 off, 2 cancellation, 3 transparency, 4 adaptive |
| `1A` | What a press switches between, one bit each: 1 off, 2 cancellation, 4 transparency, 8 adaptive. Two at least; they keep it, but never report it |
| `1B` | Noise control with one earbud |
| `1C` | Digital Crown: 1 reversed, 2 normal |
| `1F` | Volume of their own sounds, 0 to 100 |
| `26` | Personalized volume |
| `28` | Conversation awareness |
| `2E` | Adaptive level, 0 to 100 |
| `34` | Lets noise control be off |

Up to 3.0, PodStudio took four others for what they aren't: `17` is how fast a double press is,
`36` lets them connect by themselves, `38` is the level of a hearing protection limit, and nobody
has documented `2A`. The names come from
[LibrePods](https://github.com/librepods-org/librepods/blob/main/docs/control_commands.md), and
what they keep to themselves from [calvados](https://github.com/kronerm/calvados).

Loud sound reduction isn't here: it's a byte of its own, 0 or 1, at handle `0x001B` of the
[same channel](#custom-transparency) as custom Transparency.

## Sharing with an iPhone

Headphones stay connected to two devices at once, but only between devices whose Bluetooth
identity is Apple's (`DeviceID = bluetooth:004C:0000:0000` in `/etc/bluetooth/main.conf`),
and they remember the identity from when they were paired. One device at a time owns them, and
the devices settle who:

| Message | |
|---|---|
| `2E` | The devices connected: two bytes, a count, and 8 bytes each, the address first |
| `0E` | Who they play for: the address, last byte first, and 0 nothing, 1 a call, 2 anything else |
| `09 00 06` | Owning them: 1 to take them, 0 to let go. They report changes the same way |
| `10` | A note for another device: its address, last byte first, a length (`u16`), `01`, and a dictionary in Apple's OPACK format |
| `11` | A note from another device, in the same format |

In `otherDeviceAudioCategory` a device says what it's doing: 100 nothing, 301 playing, 501 a
call. One that starts something takes them if it's at least as important as what the owner is
doing. A note with `SetOwnershipToFalse` asks the owner to let go. Pausing gives nothing back.

`04 00 04 00 10 00`, for example, carries `playingApp`, `hostStreamingState` (`YES` or `NO`),
`btAddress`, `btName` and `otherDeviceAudioCategory`.

In their broadcasts, byte 8 after the type and length has the number of devices in the upper
six bits, and in the lower two 0 idle, 1 music, 2 a call, 3 ringing.

The messages come from [LibrePods](https://github.com/librepods-org/librepods) and its
[linux-parity fork](https://github.com/mhijazi1/librepods); the rules and the meaning of the
categories were measured there and in
[airpods-linux](https://github.com/RSLLES/airpods-linux). The broadcast byte comes from
[autopods](https://github.com/voltcrash/autopods). No code from them is used here.

### Keeping quiet while the other device plays

Measured with AirPods Pro 3: they go to whoever sends them sound, whoever owns them. One second
of silence from the computer stopped the music on an iPhone within half a second. Browsers keep
their output open for some ten seconds after a pause, and PipeWire starts it again five seconds
after the headphones take the stream away, so the iPhone stopped just after getting them back.

While the other device plays, PodStudio makes an output that leads nowhere the default one, and
goes back when it stops or when something plays here. A sound that lasts over two seconds counts
as playing; notifications don't.

## Custom Transparency

Not an AAP message: headphones keep it in a characteristic
(`d5621cc1-f7ab-45db-9403-9eaf744d5390`, handle `0x0018`), over classic Bluetooth's ATT on
`PSM 0x001F`. They refuse to show it (error `0E`) unless the computer has Apple's Bluetooth
identity; see [Sharing](#sharing-with-an-iphone). It holds 25 or 26 little-endian floats:

| Floats | |
|---|---|
| 1 | On (1) or off (0) |
| 12 for the left ear, then 12 for the right | Eight corrections from a hearing test, how loud (-1 to 1), tone (-1 to 1), conversation boost (0 or 1), and noise reduction (0 to 1) |
| 1, on some models | How loud your own voice is |

PodStudio reads the values, changes only the ones it shows, and closes the channel right away.
AirPods Pro 3 were seen to disconnect after half a minute when it's opened before their sound
channel ([measurements](https://github.com/Taardisaa/airpods-transparency-linux/blob/main/docs/hardware-validation.md)).
The layout comes from [LibrePods](https://github.com/librepods-org/librepods).

Up to 2.3, PodStudio sent conversation boost in opcode `0x53`. That message is for something
else.

## Heart rate

AirPods Pro 3 and Powerbeats Pro 2 have a sensor for it. All sensors share opcode `0x17`:
`04 00 04 00 17 00 00 00 10 00`, the length (`u16`) and a Protocol Buffers message.

Two things keep it from showing up:

- **Room for long messages.** They leave out the sensors whose description doesn't fit in
  one message, and this one takes over 900 bytes. Linux says it takes 672 unless told
  otherwise, so set the incoming MTU of the channel before connecting. With 672, AirPods
  Pro 3 (9B47) list motion (`0x10`), activity (`0x0E`) and sound level (`0x12`), and accept
  the start command without ever measuring. With 2048 they also list `0x13` and the heart
  rate, `0x14`.
- **Having the headphones.** They only list their sensors to the device that owns them, and
  only measure for it.

| Message | |
|---|---|
| Ask for the sensors | `22 00` |
| The list | One field 5 for each: its number in field 1, and its name. The one to look for is `HeartRateService` |
| Start or stop | `08 SEQ 10 02 42 0b 08 SENSOR 10 02 1a 05 01`, then microseconds between readings (`u32`): 1000000, or 0 to stop |
| A reading | Field 7: the sensor in field 1, and 18 bytes in field 3: `01`, beats per minute, how sure (from `80` up is good), a counter and a time |

The first four or so after a start are unsure and often far off, so PodStudio drops them: the
first good one takes about six seconds. A longer message follows the stop.
Setting `0x30` says whether the headphones may measure at all (1 yes, 2 no).

PodStudio measures only after you press Measure, and stops when you press Stop or they
disconnect. The last half hour stays in the app's memory: it's never saved, and it's left out
of the state file and of diagnostics.

These facts come from [autopods](https://github.com/voltcrash/autopods) and
[Linux Client for AirPods Pro](https://github.com/ozankenangungor/linux-client-for-airpods-pro), and the one about long messages from arctumn, in
[LibrePods](https://github.com/librepods-org/librepods/pull/702).
No code from them is used here.

## Head tracking

It's another sensor of the [heart rate](#heart-rate)'s list, asked for and stopped the same way,
here every 40 ms. Look for the one whose entry says `devmotion`: on AirPods Pro 3 it's number 16,
next to 14, `activity`. Each reading is 58 bytes. Find them through the Protocol Buffers fields and
not at a fixed place in the packet, since the message number before them takes one or two bytes:

| Bytes | What |
|---|---|
| 0 | 1 |
| 1–8 | Time, in nanoseconds |
| 20–25 | The earbud's turn: x, y and z of a unit quaternion, 32768 being 1. The real part is left out and never negative |
| 26–31 | How fast it turns around x, y and z, 512 being one radian per second |
| 44–49 | Gravity on x, y and z, 1024 being 1 g |

Integers are signed, 16 bits, little endian. The quaternion goes from the earbud to a world whose
third axis points up: turning gravity with it leaves only that axis, and it matches the speed of
turn (R² 0.99 over ten seconds).

[LibrePods](https://github.com/librepods-org/librepods/pull/887) and
[MousePods](https://github.com/starman-tech/Mousepods/blob/main/docs/DISCOVERIES.md) described these
readings before; the second one has more of the fields, and the sensors of AirPods 3, which speak
another protocol.

The list's entry also has `H2HTransformation`, eight bytes: x, y, z and w of how the earbud sits.
Turned by it, gravity falls on the head's second axis, so the angles are the head's and not the
earbud's, with nothing to calibrate. PodStudio measures them from where the head points when it's
turned on. This part comes from one pair of AirPods Pro 3.

[Spatial Audio](../crates/podstudio-linux/spatial/README.md) uses the same readings, with the
speed too: what leaves the computer takes some 0.2 seconds to sound, so it places the speakers
where the head is about to be. Its front moves to wherever the head stays still for four seconds.
The headphones only measure while something sounds.

## Microphone

Checked on AirPods Pro 3. After the start message, the headphones answer and send packets
like this while there's something to hear, and nothing during silence:

| Bytes | |
|---|---|
| 0–7 | `04 00 04 00 58 00 01 00` |
| 8–21 | Lengths and a clock in milliseconds |
| 22– | Usually four frames: time (`u32`, 1/24000 s, 180 apart), size (`u8`) and AAC-ELD data |

Each frame decodes to 480 mono samples. The decoder has to be told 48 kHz
(`AudioSpecificConfig` `F8 E6 30 00`), but the audio is 64 kHz: 7.5 ms per frame. The message
bytes and that last detail were first published by [WPods](https://github.com/FPNDev/wpods)
and [linpods](https://github.com/DriftDeV/linpods). No code from them is used here.

With nothing playing for about two seconds, a quarter of the microphone packets are lost
([measurements](https://github.com/superultrainc/pods/issues/88)), so play silence meanwhile.

Sending the stop message while audio is playing sometimes leaves one earbud silent until the
A2DP stream restarts ([several reports](https://github.com/FPNDev/wpods/issues/10), and seen
on AirPods Pro 3 here). Send it while the stream is suspended. Waiting for that moment is an
idea from [pods](https://github.com/superultrainc/pods).

## Models

| Family | Supported Models (`PID`) | Capabilities |
|---|---|---|
| **AirPods Pro** | Pro 1 (`0x200E`), Pro 2 Lightning (`0x2014`), Pro 2 USB-C (`0x2024`), **Pro 3 (`0x2027`)** | ANC, Transparency, Adaptive, Off Unlock (`0x34`), Conversation Awareness, IMU Head Tracking, Custom Transparency, Case Battery |
| **AirPods** | Gen 1 (`0x2002`), Gen 2 (`0x200F`), Gen 3 (`0x2013`), AirPods 4 (`0x2019`), **AirPods 4 ANC (`0x201B`)**, **AirPods 5 (`0x2036`, wireless charging `0x2030`)** | Ear Detection, Auto-Pause, Stem Controls, Head Tracking (Gen 3/4), Full ANC/Adaptive on 4 ANC and 5 |
| **AirPods Max** | Lightning (`0x200A`), **USB-C (`0x201F`)**, **Max 2 (`0x202D`)** | Single Battery, ANC / Transparency / Off, Digital Crown Direction (`0x1C`), Head Tracking IMU |
| **Beats In-Ear** | Powerbeats³ (`0x2003`), BeatsX (`0x2005`), Powerbeats Pro (`0x200B`), Powerbeats (`0x200D`), Beats Flex (`0x2010`), Studio Buds (`0x2011`), **Beats Fit Pro (`0x2012`)**, Studio Buds+ (`0x2016`), Solo Buds (`0x2026`), **Powerbeats Pro 2 (`0x201D`, `0x2028`)**, Powerbeats Fit (`0x202F`) | Model-specific ANC/Transparency, Adaptive (Powerbeats Pro 2), Ear Detection, Case Battery |
| **Beats Over-Ear** | Solo³ (`0x2006`), Studio³ (`0x2009`), Solo Pro (`0x200C`), **Studio Pro (`0x2017`)**, **Solo 4 (`0x2025`)** | Single Battery, ANC/Transparency (ANC models), Head Tracking IMU (Studio Pro / Solo 4) |

## Broadcasts

Headphones that aren't connected announce their battery from a random address that changes
every few minutes. The part in the clear has it in steps of 10%; the exact levels are
encrypted. Offsets in the `0x07` record:

| Bytes | |
|---|---|
| 2 | `01` normally, `00` while pairing |
| 3–4 | Model |
| 5 | Bit 5: the main earbud is the left one. Bit 6: the earbud sending this is in the case. Bits 1 and 3: in the ear |
| 6 | Battery: main earbud in the low half, the other one in the high half |
| 7 | Low half: case battery. Bits 4, 5 and 6: main earbud, the other one and the case charging |
| 8 | Bit 3: lid closed. Bits 0–2: times opened |
| 10 | What they're doing: `00` is not connected to anything |
| 11–26 | One AES-128 block. Decrypted, bytes 1, 2 and 3 are main earbud, the other one and case: bit 7 is charging, the rest the percentage, `7F` unknown |

Once connected, PodStudio asks the headphones for their two keys (`04 00 04 00 30 00 05 00`).
The answer (`31 00`) has how many there are and, for each one, a tag, the length (big-endian),
a zero and the key. Tag `01` tells whether a random address is theirs (the `ah` function in
the Bluetooth specification, with the key's bytes reversed), and tag `04` opens the block.

The keys are saved in `~/.config/podstudio/keys.json`, readable only by you, and never appear
in Diagnostics. They're worth keeping private: with them, someone nearby could recognise your
headphones.

Until the headphones have connected once with PodStudio running, or if they don't hand over
their keys, only the model and a strong signal are checked. Someone with the same model right
next to you can then be mistaken for you.

The layout and the keys were worked out by
[LibrePods](https://github.com/librepods-org/librepods) and
[pods](https://github.com/superultrainc/pods). The code here is our own.
