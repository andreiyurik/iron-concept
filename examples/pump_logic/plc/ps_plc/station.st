PROGRAM Station
VAR_INPUT
  station_run : BOOL;
  station_reset : BOOL;
  pump_1_contactor_closed : BOOL;
  pump_1_motor_current : REAL;
  pump_2_contactor_closed : BOOL;
  pump_2_motor_current : REAL;
END_VAR
VAR_OUTPUT
  station_running : BOOL;
  pump_1_contactor : BOOL;
  pump_1_running : BOOL;
  pump_1_fault : BOOL;
  pump_2_contactor : BOOL;
  pump_2_running : BOOL;
  pump_2_fault : BOOL;
END_VAR
VAR
  pump_1 : FB_Pump;
  pump_2 : FB_Pump;
  started : R_TRIG;
  duty_is_pump_2 : BOOL := TRUE;
END_VAR
  started(CLK := station_run);
  IF started.Q THEN
    duty_is_pump_2 := NOT duty_is_pump_2;
  END_IF;
  IF pump_1.fault THEN
    duty_is_pump_2 := TRUE;
  ELSIF pump_2.fault THEN
    duty_is_pump_2 := FALSE;
  END_IF;

  pump_1(request := station_run AND NOT duty_is_pump_2,
         reset := station_reset,
         contactor_closed := pump_1_contactor_closed,
         motor_current := pump_1_motor_current,
         current_limit := 12.0);
  pump_2(request := station_run AND duty_is_pump_2,
         reset := station_reset,
         contactor_closed := pump_2_contactor_closed,
         motor_current := pump_2_motor_current,
         current_limit := 12.0);

  pump_1_contactor := pump_1.contactor;
  pump_1_running := pump_1.running;
  pump_1_fault := pump_1.fault;
  pump_2_contactor := pump_2.contactor;
  pump_2_running := pump_2.running;
  pump_2_fault := pump_2.fault;
  station_running := pump_1.running OR pump_2.running;
END_PROGRAM
