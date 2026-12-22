CONFIGURATION station_plc
  RESOURCE cpu ON PLC
    TASK main_task(INTERVAL := T#100ms, PRIORITY := 1);
    PROGRAM station WITH main_task : Station;
  END_RESOURCE
END_CONFIGURATION
