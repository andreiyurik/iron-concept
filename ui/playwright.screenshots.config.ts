import { defineConfig } from '@playwright/test';
import e2e, { ironServer } from './playwright.config';

export default defineConfig({
  ...e2e,
  testDir: './screenshots',
  timeout: 900_000,
  webServer: ironServer([
    'zone_1.air_temperature=sine:24:40:240s',
    'zone_1.humidity=walk:74:1.2:55:88',
    'zone_1.co2=sine:650:1100:420s',
    'zone_1.soil_moisture_bed_a=sine:32:52:300s',
    'zone_1.soil_moisture_bed_b=walk:44:0.6:30:60',
    'zone_2.air_temperature=sine:21:29:300s',
    'zone_2.humidity=walk:66:1:50:85',
    'zone_2.soil_moisture_tray_a=sine:28:50:360s',
    'zone_2.soil_moisture_tray_b=walk:47:0.5:38:60',
    'site.outdoor_temperature=sine:6:16:600s',
    'site.water_tank_level=walk:68:0.4:40:90',
    'site.irrigation_pump_running=cycle:45s:false:true',
  ]),
});
