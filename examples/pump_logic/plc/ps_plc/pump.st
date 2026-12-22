FUNCTION_BLOCK FB_Pump
VAR_INPUT
  request : BOOL;
  reset : BOOL;
  contactor_closed : BOOL;
  motor_current : REAL;
  current_limit : REAL;
END_VAR
VAR_OUTPUT
  contactor : BOOL;
  running : BOOL;
  fault : BOOL;
END_VAR
VAR
  no_feedback : TON;
  overcurrent : TON;
  reset_pressed : R_TRIG;
END_VAR
  reset_pressed(CLK := reset);
  no_feedback(IN := contactor AND NOT contactor_closed, PT := T#3s);
  overcurrent(IN := motor_current > current_limit, PT := T#2s);
  IF no_feedback.Q OR overcurrent.Q THEN
    fault := TRUE;
  ELSIF reset_pressed.Q THEN
    fault := FALSE;
  END_IF;
  contactor := request AND NOT fault;
  running := contactor AND contactor_closed;
END_FUNCTION_BLOCK
