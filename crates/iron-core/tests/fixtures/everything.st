(* Levels & <limits> of the "station" *)
TYPE
  Level : (low, normal, high) := normal; (* ordered *)
  Percent : INT(0..100) := 50;
  Readings : ARRAY[0..2, 1..2] OF REAL := [1.0, 2(2.5), 3.0, 2(0.0)];
END_TYPE

(* One sample *)
TYPE Sample : STRUCT
    level : Level;
    value : REAL := -1.5;
    label : STRING[20] := 'a $'quoted$' & <b>';
  END_STRUCT;
END_TYPE

FUNCTION F_Clamp : REAL
VAR_INPUT
  value, top : REAL;
END_VAR
  IF value > top THEN
    F_Clamp := top;
  ELSE
    F_Clamp := value;
  END_IF;
END_FUNCTION

FUNCTION_BLOCK FB_Record
VAR_INPUT
  value : REAL;
END_VAR
VAR_OUTPUT
  last : REAL;
END_VAR
VAR RETAIN
  total : LREAL;
END_VAR
VAR
  sample : Sample := (value := 2.0);
  wait : TIME := T#1s500ms;
END_VAR
VAR_EXTERNAL
  shared : INT;
END_VAR
VAR_EXTERNAL CONSTANT
  ceiling : REAL;
END_VAR
  sample.value := F_Clamp(value := value, top := ceiling); (* 1 < 2 && "x" *)
  last := sample.value;
  shared := shared + 1;
END_FUNCTION_BLOCK
