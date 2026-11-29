# Components

| Part | Model | What for |
|---|---|---|
| Computer | Raspberry Pi 5 Model B, 8GB | Runs Junior |
| Microcontroller | STMicroelectronics STM32F4DISCOVERY (STM32F407VG) | Drives the face |
| Face | MAX7219 8x8 LED matrix module | Emotions, thinking, sleeping |
| Motor driver | L298N dual H-bridge module | Drives the motors, left and right side |
| Chassis | Waveshare Smart Series robot chassis kit: 4 wheels, 4 TT motors wired as a left and a right pair | Body |
| Microphone | MI-305 USB mini microphone | Listening |
| Speaker | HK-5002 USB mini stereo speaker, 2 x 0.5 W | Talking |
| Power | INIU 10000 mAh Ultra Mini power bank, 45 W fast charging | Powers the Pi and everything on USB |
| Motor power | 6 × AA battery pack | Powers the motors, through the L298N |

## Connections

- **Motors**: L298N direction on Pi GPIO 17, 22, 23, 24; speed (PWM) on GPIO 12 and 13.
- **Face**: Pi UART0 (GPIO 14 TX, GPIO 15 RX) to the STM32's USART2 (PA3 RX, PA2 TX), 115200 8N1, with a shared ground. MAX7219 on the STM32's SPI2: DIN to PB15, CLK to PB13, CS to PB12, VCC to 5V.
- **Microphone, speaker**: USB on the Pi.

No camera is fitted yet: for `look`, any USB (UVC) webcam works.
