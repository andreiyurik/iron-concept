PROGRAM Bench
VAR_INPUT
  pump_run : BOOL;
  pump_reset : BOOL;
  pump_contactor_closed : BOOL;
  pump_suction_ok : BOOL;
  pump_motor_current : REAL;
END_VAR
VAR_OUTPUT
  pump_contactor : BOOL;
  pump_running : BOOL;
  pump_fault : BOOL;
END_VAR
VAR
  pump : FB_ProtectedPump;
END_VAR
  pump(request := pump_run,
       reset := pump_reset,
       contactor_closed := pump_contactor_closed,
       suction_ok := pump_suction_ok,
       motor_current := pump_motor_current,
       current_limit := 13.2);
  pump_contactor := pump.contactor;
  pump_running := pump.running;
  pump_fault := pump.fault;
END_PROGRAM

CONFIGURATION bench_plc
  RESOURCE cpu ON PLC
    TASK main_task(INTERVAL := T#100ms, PRIORITY := 1);
    PROGRAM bench WITH main_task : Bench;
  END_RESOURCE
END_CONFIGURATION
