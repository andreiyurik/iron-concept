PROGRAM Station
VAR_INPUT
  station_pressure : REAL;
  pump_1_run : BOOL;
  pump_1_reset : BOOL;
  pump_1_contactor_closed : BOOL;
  pump_1_suction_ok : BOOL;
  pump_1_motor_current : REAL;
  pump_2_run : BOOL;
  pump_2_reset : BOOL;
  pump_2_contactor_closed : BOOL;
  pump_2_suction_ok : BOOL;
  pump_2_motor_current : REAL;
END_VAR
VAR_OUTPUT
  pump_1_contactor : BOOL;
  pump_1_running : BOOL;
  pump_1_fault : BOOL;
  pump_2_contactor : BOOL;
  pump_2_running : BOOL;
  pump_2_fault : BOOL;
END_VAR
VAR
  pump_1 : FB_ProtectedPump;
  pump_2 : FB_ProtectedPump;
  over_pressure : BOOL;
END_VAR
VAR CONSTANT
  PRESSURE_LIMIT : REAL := 6.0;
END_VAR
  IF station_pressure > PRESSURE_LIMIT THEN
    over_pressure := TRUE;
  ELSIF NOT pump_1_run AND NOT pump_2_run THEN
    over_pressure := FALSE;
  END_IF;

  pump_1(request := pump_1_run AND NOT over_pressure,
         reset := pump_1_reset,
         contactor_closed := pump_1_contactor_closed,
         suction_ok := pump_1_suction_ok,
         motor_current := pump_1_motor_current,
         current_limit := 13.2);
  pump_1_contactor := pump_1.contactor;
  pump_1_running := pump_1.running;
  pump_1_fault := pump_1.fault;

  pump_2(request := pump_2_run AND NOT over_pressure,
         reset := pump_2_reset,
         contactor_closed := pump_2_contactor_closed,
         suction_ok := pump_2_suction_ok,
         motor_current := pump_2_motor_current,
         current_limit := 19.8);
  pump_2_contactor := pump_2.contactor;
  pump_2_running := pump_2.running;
  pump_2_fault := pump_2.fault;
END_PROGRAM

CONFIGURATION station_plc
  RESOURCE cpu ON PLC
    TASK main_task(INTERVAL := T#100ms, PRIORITY := 1);
    PROGRAM station WITH main_task : Station;
  END_RESOURCE
END_CONFIGURATION
