FUNCTION_BLOCK FB_ProtectedPump
VAR_INPUT
  request : BOOL;
  reset : BOOL;
  contactor_closed : BOOL;
  suction_ok : BOOL;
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
  dry_run : TON;
  overcurrent : TON;
  reset_pressed : R_TRIG;
  start_pressed : R_TRIG;
END_VAR
  reset_pressed(CLK := reset);
  start_pressed(CLK := request);
  no_feedback(IN := contactor AND NOT contactor_closed, PT := T#3s);
  dry_run(IN := contactor AND NOT suction_ok, PT := T#2s);
  overcurrent(IN := motor_current > current_limit, PT := T#2s);
  IF no_feedback.Q OR dry_run.Q OR overcurrent.Q THEN
    fault := TRUE;
  ELSIF reset_pressed.Q THEN
    fault := FALSE;
  END_IF;
  IF fault OR NOT request THEN
    contactor := FALSE;
  ELSIF start_pressed.Q THEN
    contactor := TRUE;
  END_IF;
  running := contactor AND contactor_closed;
END_FUNCTION_BLOCK
