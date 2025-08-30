# Mmwave WLED control

Control an interactive LED installation over the network using a mmwave radar

### Working Principle

The ESP constantly gets new speed and position updates from the radar.

The average speed of all targets controls the lightness of the LED rainbow effect.

The x coordinate of each target places a "dot" at the top of the frame to show their position.

All the effects are calculated in realtime and streamed to WLED as quickly as possible using
their DNRGB protocol that works over UDP and allows to address more than 490 LEDs at the same time.
More information about the protocol can be found [here](https://kno.wled.ge/interfaces/udp-realtime/).

### Required Components

- ESP32S3
- HLK-LD2450
- An LED installation running WLED connected to the same network as the ESP32S3
