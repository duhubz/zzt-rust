{
	VG-001 Phase 1 instrumented Reconstruction-of-ZZT oracle driver.

	This program is copied into the generated build directory by
	`instrument.py`; it is not part of the vendored reference tree. It reads the
	line-oriented `.trc` file produced from a committed JSON trace, forces the
	Random seed and CurrentTick, injects keys one reference cycle ahead (the
	reference polls input at the end of a cycle), and writes 80x25 raw
	character/attribute dumps for each checkpoint.
}

{$I-}
program Oracle;

uses Crt, Dos, Video, Keys, Sounds, Input, TxtWind, GameVars, Elements, Editor, Oop, Game;

const
	MAX_EVENTS = 64;
	MAX_CHECKPOINTS = 32;
	REGION_BOARD = 1;
	REGION_SIDEBAR = 2;
	REGION_MESSAGE = 4;
	REGION_TEXT_WINDOW = 8;
	REGION_MONITOR = 16;
	REGION_MENU = 32;

type
	TOracleEvent = record
		Tick: integer;
		Key: string[20];
	end;
	TOracleCheckpoint = record
		Tick: integer;
		Regions: integer;
		State: boolean;
	end;
	THexByte = string[2];
	THexString = string[255];

var
	Events: array[1..MAX_EVENTS] of TOracleEvent;
	EventCount: integer;
	Checkpoints: array[1..MAX_CHECKPOINTS] of TOracleCheckpoint;
	CheckpointCount: integer;
	TraceWorld: string[120];
	TraceBoard, TraceTick, TraceSpeed: integer;
	TraceSeed: cardinal;
	PlayerX, PlayerY: integer;
	HasPlayer: boolean;
	MaxTick: integer;
	DumpDir: string[160];

function FirstWord(const line: string): string;
	var
		i: integer;
	begin
		i := Pos(' ', line);
		if i = 0 then
			FirstWord := line
		else
			FirstWord := Copy(line, 1, i - 1);
	end;

function RestAfterWord(const line: string): string;
	var
		i: integer;
		result: string;
	begin
		i := Pos(' ', line);
		if i = 0 then
			RestAfterWord := ''
		else begin
			result := Copy(line, i + 1, Length(line) - i);
			while (Length(result) > 0) and (result[1] = ' ') do
				Delete(result, 1, 1);
			RestAfterWord := result;
		end;
	end;

function ParseInt(const text: string): integer;
	var
		value, code: integer;
	begin
		Val(text, value, code);
		if code <> 0 then
			value := 0;
		ParseInt := value;
	end;

function ParseCardinal(const text: string): cardinal;
	var
		value: cardinal;
		code: integer;
	begin
		Val(text, value, code);
		if code <> 0 then
			value := 0;
		ParseCardinal := value;
	end;

procedure ReadTrace(const filename: string);
	var
		f: text;
		line, word, rest, key, region: string;
		tick, regions: integer;
	begin
		EventCount := 0;
		CheckpointCount := 0;
		TraceWorld := '';
		TraceBoard := 0;
		TraceSeed := 12345;
		TraceTick := 0;
		TraceSpeed := 4;
		HasPlayer := false;
		MaxTick := 0;

		Assign(f, filename);
		Reset(f);
		while not Eof(f) do begin
			Readln(f, line);
			word := FirstWord(line);
			rest := RestAfterWord(line);
			if word = 'world' then
				TraceWorld := rest
			else if word = 'board' then
				TraceBoard := ParseInt(rest)
			else if word = 'seed' then
				TraceSeed := ParseCardinal(rest)
			else if word = 'tick' then
				TraceTick := ParseInt(rest)
			else if word = 'speed' then
				TraceSpeed := ParseInt(rest)
			else if word = 'player' then begin
				HasPlayer := true;
				PlayerX := ParseInt(FirstWord(rest));
				PlayerY := ParseInt(RestAfterWord(rest));
			end else if word = 'event' then begin
				if EventCount < MAX_EVENTS then begin
					Inc(EventCount);
					Events[EventCount].Tick := ParseInt(FirstWord(rest));
					Events[EventCount].Key := RestAfterWord(rest);
					if Events[EventCount].Tick > MaxTick then
						MaxTick := Events[EventCount].Tick;
				end;
			end else if word = 'checkpoint' then begin
				if CheckpointCount < MAX_CHECKPOINTS then begin
					Inc(CheckpointCount);
					Checkpoints[CheckpointCount].Tick := ParseInt(FirstWord(rest));
					regions := 0;
					Checkpoints[CheckpointCount].State := false;
					rest := RestAfterWord(rest);
					while Length(rest) > 0 do begin
						region := FirstWord(rest);
						if region = 'board' then
							regions := regions or REGION_BOARD
						else if region = 'sidebar' then
							regions := regions or REGION_SIDEBAR
						else if region = 'message' then
							regions := regions or REGION_MESSAGE
						else if region = 'text_window' then
							regions := regions or REGION_TEXT_WINDOW
						else if region = 'monitor' then
							regions := regions or REGION_MONITOR
						else if region = 'menu' then
							regions := regions or REGION_MENU
						else if region = 'state' then
							Checkpoints[CheckpointCount].State := true;
						rest := RestAfterWord(rest);
					end;
					Checkpoints[CheckpointCount].Regions := regions;
					if Checkpoints[CheckpointCount].Tick > MaxTick then
						MaxTick := Checkpoints[CheckpointCount].Tick;
				end;
			end;
		end;
		Close(f);
	end;

function HasCheckpoint(tick: integer): boolean;
	var
		i: integer;
	begin
		HasCheckpoint := false;
		for i := 1 to CheckpointCount do
			if Checkpoints[i].Tick = tick then
				HasCheckpoint := true;
	end;

function HasStateCheckpoint(tick: integer): boolean;
	var
		i: integer;
	begin
		HasStateCheckpoint := false;
		for i := 1 to CheckpointCount do
			if (Checkpoints[i].Tick = tick) and Checkpoints[i].State then
				HasStateCheckpoint := true;
	end;

procedure InjectKeyForTick(tick: integer);
	var
		i: integer;
		key: string[20];
		code: char;
		deltaX, deltaY: integer;
		shift: boolean;
	begin
		OracleInputKey := 0;
		OracleDeltaX := 0;
		OracleDeltaY := 0;
		OracleShift := false;
		for i := 1 to EventCount do begin
			if Events[i].Tick = tick then begin
				key := Events[i].Key;
				shift := false;
				if Pos('Shift+', key) = 1 then begin
					shift := true;
					Delete(key, 1, 6);
				end;
				deltaX := 0;
				deltaY := 0;
				if key = 'Up' then begin
					code := KEY_UP;
					deltaY := -1;
				end else if key = 'Down' then begin
					code := KEY_DOWN;
					deltaY := 1;
				end else if key = 'Left' then begin
					code := KEY_LEFT;
					deltaX := -1;
				end else if key = 'Right' then begin
					code := KEY_RIGHT;
					deltaX := 1;
				end else if key = 'Space' then
					code := ' '
				else if key = 'Esc' then
					code := KEY_ESCAPE
				else if key = 'Enter' then
					code := KEY_ENTER
				else if key = 'Backspace' then
					code := KEY_BACKSPACE
				else if key = 'PageUp' then
					code := KEY_PAGE_UP
				else if key = 'PageDown' then
					code := KEY_PAGE_DOWN
				else if Length(key) > 0 then
					code := UpCase(key[1])
				else
					code := #0;
				OracleInputKey := Ord(code);
				OracleDeltaX := deltaX;
				OracleDeltaY := deltaY;
				OracleShift := shift;
			end;
		end;
	end;

procedure DumpScreen(tick: integer);
	var
		f: file of byte;
		buffer: array[0..3999] of byte;
		tickStr: string[12];
		name: string[200];
		x, y: integer;
	begin
		Str(tick, tickStr);
		name := DumpDir + tickStr + '.bin';
		Assign(f, name);
		Rewrite(f);
		Move(VideoScreen, buffer, 4000);
		if TxtWind.OracleTextWindowActive then begin
			for y := TextWindowY to TextWindowY + TextWindowHeight do
				for x := TextWindowX to TextWindowX + TextWindowWidth + 4 - 1 do begin
					buffer[(y * 80 + x) * 2] := TxtWind.OracleTextWindowScreen[(y * 80 + x) * 2];
					buffer[(y * 80 + x) * 2 + 1] := TxtWind.OracleTextWindowScreen[(y * 80 + x) * 2 + 1];
				end;
		end;
		BlockWrite(f, buffer, 4000);
		Close(f);
	end;

function HexByte(value: byte): THexByte;
	const
		digits = '0123456789abcdef';
	begin
		HexByte := digits[(value shr 4) + 1] + digits[(value and $0F) + 1];
	end;

function HexString(const text: string): THexString;
	var
		i: integer;
		result: THexString;
	begin
		result := '';
		for i := 1 to Length(text) do
			result := result + HexByte(Ord(text[i]));
		HexString := result;
	end;

procedure DumpState(tick: integer);
	var
		f: text;
		tickStr: string[12];
		name: string[200];
		keys: string[7];
		i, j, x, y: integer;
		a, b, c, d: integer;
		savedSeed: longint;
		value: byte;
	begin
		Str(tick, tickStr);
		name := DumpDir + tickStr + '.state';
		Assign(f, name);
		Rewrite(f);

		// Version 1 canonical state dump (docs/spec/phase-b.md). Records appear
		// in the documented order; empty hex fields are written without a
		// trailing space.
		Writeln(f, 'version 1');
		Writeln(f, 'tick ', tick);
		Writeln(f, 'tick_time ', TickTimeDuration);
		Writeln(f, 'player_char ', Ord(ElementDefs[E_PLAYER].Character));

		// Probe a copy of the RNG state and restore the live seed. `Random`
		// advances `RandSeed`, so four calls on the copy leave the game RNG
		// untouched.
		savedSeed := RandSeed;
		a := Random(100);
		b := Random(100);
		c := Random(100);
		d := Random(100);
		RandSeed := savedSeed;
		Writeln(f, 'rng_probe ', a, ' ', b, ' ', c, ' ', d);

		keys := '';
		for i := 1 to 7 do
			if World.Info.Keys[i] then
				keys := keys + '1'
			else
				keys := keys + '0';
		Write(f, 'world ', World.Info.Ammo, ' ', World.Info.Gems, ' ',
			World.Info.Health, ' ', World.Info.CurrentBoard, ' ',
			World.Info.Torches, ' ', World.Info.TorchTicks, ' ',
			World.Info.EnergizerTicks, ' ', World.Info.Score, ' ',
			World.Info.BoardTimeSec, ' ', World.Info.BoardTimeHsec, ' ');
		if World.Info.IsSave then
			Write(f, '1')
		else
			Write(f, '0');
		Write(f, ' ', keys, ' ', Length(World.Info.Name));
		if Length(World.Info.Name) > 0 then
			Write(f, ' ', HexString(World.Info.Name));
		Writeln(f);

		for i := 1 to MAX_FLAG do begin
			Write(f, 'flag ', i, ' ', Length(World.Info.Flags[i]));
			if Length(World.Info.Flags[i]) > 0 then
				Write(f, ' ', HexString(World.Info.Flags[i]));
			Writeln(f);
		end;

		Write(f, 'board ', Length(Board.Name));
		if Length(Board.Name) > 0 then
			Write(f, ' ', HexString(Board.Name));
		Write(f, ' ', Board.Info.MaxShots, ' ');
		if Board.Info.IsDark then
			Write(f, '1')
		else
			Write(f, '0');
		Write(f, ' ', Board.Info.NeighborBoards[0], ' ',
			Board.Info.NeighborBoards[1], ' ', Board.Info.NeighborBoards[2],
			' ', Board.Info.NeighborBoards[3], ' ');
		if Board.Info.ReenterWhenZapped then
			Write(f, '1')
		else
			Write(f, '0');
		Write(f, ' ', Length(Board.Info.Message));
		if Length(Board.Info.Message) > 0 then
			Write(f, ' ', HexString(Board.Info.Message));
		Write(f, ' ', Board.Info.StartPlayerX, ' ', Board.Info.StartPlayerY,
			' ', Board.Info.TimeLimitSec, ' ', Board.StatCount + 1);
		Writeln(f);

		for y := 1 to BOARD_HEIGHT do begin
			Write(f, 'row ', y);
			for x := 1 to BOARD_WIDTH do
				Write(f, ' ', Board.Tiles[x][y].Element, ':',
					Board.Tiles[x][y].Color);
			Writeln(f);
		end;

		for i := 0 to Board.StatCount do
			with Board.Stats[i] do begin
				Write(f, 'stat ', i, ' ', X, ' ', Y, ' ', StepX, ' ', StepY,
					' ', Cycle, ' ', P1, ' ', P2, ' ', P3, ' ', Follower,
					' ', Leader, ' ', Under.Element, ' ', Under.Color, ' ',
					DataPos, ' ', DataLen);
				// `Data` points at the raw program bytes; read them through the
				// pointer instead of `Length(Data^)` (docs/spec/phase-b.md).
				if DataLen > 0 then begin
					Write(f, ' ');
					for j := 0 to DataLen - 1 do begin
						Move(Pointer(PtrUInt(Data) + PtrUInt(j))^, value, 1);
						Write(f, HexByte(value));
					end;
				end;
				Writeln(f);
			end;

		// Diagnostic only; `normalize_state` drops every line whose first token
		// is `sound` (DIV-030/DIV-044).
		Writeln(f, 'sound buffer_pos ', SoundBufferPos);
		Writeln(f, 'sound duration_counter ', SoundDurationCounter);
		Write(f, 'sound is_playing ');
		if SoundIsPlaying then
			Write(f, '1')
		else
			Write(f, '0');
		Writeln(f);
		Writeln(f, 'sound current_priority ', SoundCurrentPriority);
		Write(f, 'sound block_queueing ');
		if SoundBlockQueueing then
			Write(f, '1')
		else
			Write(f, '0');
		Writeln(f);
		Write(f, 'sound buffer ', Length(SoundBuffer));
		if Length(SoundBuffer) > 0 then begin
			Write(f, ' ');
			for j := 1 to Length(SoundBuffer) do
				Write(f, HexByte(Ord(SoundBuffer[j])));
		end;
		Writeln(f);

		Close(f);
	end;

procedure DrawSidebar;
	begin
		SidebarClear;
		SidebarClearLine(0);
		SidebarClearLine(1);
		SidebarClearLine(2);
		VideoWriteText(61, 0, $1F, '    - - - - -      ');
		VideoWriteText(62, 1, $70, '      ZZT      ');
		VideoWriteText(61, 2, $1F, '    - - - - -      ');
		if GameStateElement = E_PLAYER then begin
			VideoWriteText(64, 7, $1E, ' Health:');
			VideoWriteText(64, 8, $1E, '   Ammo:');
			VideoWriteText(64, 9, $1E, 'Torches:');
			VideoWriteText(64, 10, $1E, '   Gems:');
			VideoWriteText(64, 11, $1E, '  Score:');
			VideoWriteText(64, 12, $1E, '   Keys:');
			VideoWriteText(62, 7, $1F, ElementDefs[E_PLAYER].Character);
			VideoWriteText(62, 8, $1B, ElementDefs[E_AMMO].Character);
			VideoWriteText(62, 9, $16, ElementDefs[E_TORCH].Character);
			VideoWriteText(62, 10, $1B, ElementDefs[E_GEM].Character);
			VideoWriteText(62, 12, $1F, ElementDefs[E_KEY].Character);
			VideoWriteText(62, 14, $70, ' T ');
			VideoWriteText(65, 14, $1F, ' Torch');
			VideoWriteText(62, 15, $30, ' B ');
			VideoWriteText(62, 16, $70, ' H ');
			VideoWriteText(65, 16, $1F, ' Help');
			VideoWriteText(67, 18, $30, ' '#24#25#26#27' ');
			VideoWriteText(72, 18, $1F, ' Move');
			VideoWriteText(61, 19, $70, ' Shift '#24#25#26#27' ');
			VideoWriteText(72, 19, $1F, ' Shoot');
			VideoWriteText(62, 21, $70, ' S ');
			VideoWriteText(65, 21, $1F, ' Save game');
			VideoWriteText(62, 22, $30, ' P ');
			VideoWriteText(65, 22, $1F, ' Pause');
			VideoWriteText(62, 23, $70, ' Q ');
			VideoWriteText(65, 23, $1F, ' Quit');
		end else if GameStateElement = E_MONITOR then begin
			DisplayMessage(0, '');
			VideoWriteText(62, 5, $1B, 'Pick a command:');
			SidebarPromptSlider(false, 66, 21, 'Game speed:;FS', TickSpeed);
			VideoWriteText(62, 21, $70, ' S ');
			VideoWriteText(62, 7, $30, ' W ');
			VideoWriteText(65, 7, $1E, ' World:');

			if Length(World.Info.Name) <> 0 then
				VideoWriteText(69, 8, $1F, World.Info.Name)
			else
				VideoWriteText(69, 8, $1F, 'Untitled');

			VideoWriteText(62, 11, $70, ' P ');
			VideoWriteText(65, 11, $1F, ' Play');
			VideoWriteText(62, 12, $30, ' R ');
			VideoWriteText(65, 12, $1E, ' Restore game');
			VideoWriteText(62, 13, $70, ' Q ');
			VideoWriteText(65, 13, $1E, ' Quit');
			VideoWriteText(62, 16, $30, ' A ');
			VideoWriteText(65, 16, $1F, ' About ZZT!');
			VideoWriteText(62, 17, $70, ' H ');
			VideoWriteText(65, 17, $1E, ' High Scores');

			if EditorEnabled then begin
				VideoWriteText(62, 18, $30, ' E ');
				VideoWriteText(65, 18, $1E, ' Board Editor');
			end;
		end;
	end;

procedure PlacePlayer(x, y: integer);
	var
		oldX, oldY: integer;
	begin
		oldX := Board.Stats[0].X;
		oldY := Board.Stats[0].Y;
		if (oldX >= 1) and (oldX <= BOARD_WIDTH) and (oldY >= 1) and (oldY <= BOARD_HEIGHT) then begin
			if Board.Tiles[oldX][oldY].Element = E_PLAYER then begin
				Board.Tiles[oldX][oldY].Element := E_EMPTY;
				Board.Tiles[oldX][oldY].Color := 0;
			end;
		end;
		Board.Stats[0].X := x;
		Board.Stats[0].Y := y;
		Board.Tiles[x][y].Element := E_PLAYER;
		Board.Tiles[x][y].Color := ElementDefs[E_PLAYER].Color;
		Board.Info.StartPlayerX := x;
		Board.Info.StartPlayerY := y;
	end;

procedure CloseTextWindow;
	var
		x, y, offset: integer;
	begin
		{ `TextWindowDrawClose` restores the screen saved at open
		  (`SRC/TXTWIND.PAS:129-145`). Cells drawn after the window opened (for
		  example the removed scroll, `SRC/ELEMENTS.PAS:1021-1040` and
		  `RemoveStat`'s `BoardDrawTile`, `SRC/GAME.PAS:927-947`) differ from the
		  captured window screen and are kept; every other cell returns to the
		  pre-window board. Restoring the saved screen instead of redrawing from
		  `Board.Tiles` avoids re-running draw procs that mutate tile colors
		  (for example `ElementStarDraw`, `SRC/ELEMENTS.PAS:669-675`). }
		for y := 0 to 24 do
			for x := 0 to 79 do begin
				offset := (y * 80 + x) * 2;
				if (VideoScreen[offset] = TxtWind.OracleTextWindowScreen[offset])
					and (VideoScreen[offset + 1] = TxtWind.OracleTextWindowScreen[offset + 1]) then begin
					VideoScreen[offset] := TxtWind.OraclePreWindowScreen[offset];
					VideoScreen[offset + 1] := TxtWind.OraclePreWindowScreen[offset + 1];
				end;
			end;
		{ If the window closed on the first cycle after it opened, no frozen
		  cycle has saved the resume index yet; `CurrentStatTicked` still names
		  the stat after the window-opening one. }
		if OracleResumePending then begin
			OracleResumeStat := CurrentStatTicked;
			OracleResumePending := false;
		end;
		TxtWind.OracleTextWindowActive := false;
		OracleResumeCycle := true;
		Input.InputKeyPressed := #0;
		Input.InputDeltaX := 0;
		Input.InputDeltaY := 0;
		Input.InputShiftPressed := false;
	end;

var
	traceFile, worldFile: string[160];
	cycle: integer;
begin
	if ParamCount < 3 then begin
		Writeln('usage: oracle <trace.trc> <world.zzt> <dump-dir>');
		Halt(1);
	end;
	traceFile := ParamStr(1);
	worldFile := ParamStr(2);
	DumpDir := ParamStr(3);
	if (Length(DumpDir) > 0) and (DumpDir[Length(DumpDir)] <> '/') and (DumpDir[Length(DumpDir)] <> '\') then
		DumpDir := DumpDir + '/';

	ReadTrace(traceFile);

	OracleMode := true;
	OracleStepMode := true;
	OraclePrimed := false;
	TxtWind.OracleTextWindowActive := false;
	TxtWind.OracleMode := true;
	OracleFirstCall := true;
	OracleStartTick := TraceTick;
	OracleSeed := longint(TraceSeed);
	Sounds.OracleFastTime := true;
	Input.OracleUseInputQueue := true;

	VideoInstall(80, Blue);
	TextWindowInit(5, 3, 50, 18);
	New(IoTmpBuf);
	VideoHideCursor;
	ClrScr;

	TickSpeed := TraceSpeed;
	// `GamePlayLoop` applies `TickTimeDuration := TickSpeed * 2` when play
	// starts (`SRC/GAME.PAS:1511`); the port applies the same value in
	// `Engine::set_tick_speed` before its pre-loop checkpoint.
	TickTimeDuration := TickSpeed * 2;
	DebugEnabled := false;
	SavedGameFileName := 'SAVED';
	SavedBoardFileName := 'TEMP';
	GenerateTransitionTable;
	WorldCreate;

	if not WorldLoad(worldFile, '', false) then begin
		Writeln('oracle: world load failed: ', worldFile);
		Halt(2);
	end;
	BoardChange(TraceBoard);
	GameStateElement := E_PLAYER;
	JustStarted := false;
	GamePaused := false;
	GamePlayExitRequested := false;
	ReturnBoardId := TraceBoard;

	// `BoardEnter` records the start position, resets the board clock, and
	// shows the dark-room hint (`SRC/GAME.PAS:1307-1319`), matching the port's
	// `begin_play` → `board_enter`.
	BoardEnter;

	if HasPlayer then
		PlacePlayer(PlayerX, PlayerY);

	TransitionDrawToBoard;
	DrawSidebar;
	GameUpdateSidebar;

	// Option A: `seed` is the RNG state at the trace's start tick, after
	// `GenerateTransitionTable`/`WorldLoad`/`BoardChange`/`PlacePlayer`
	// (`SRC/GAME.PAS:125-145` consumes the startup `Random(1500)` calls).
	RandSeed := longint(TraceSeed);
	CurrentTick := TraceTick;

	if HasCheckpoint(TraceTick) then begin
		DumpScreen(TraceTick);
		if HasStateCheckpoint(TraceTick) then
			DumpState(TraceTick);
	end;

	for cycle := TraceTick to MaxTick do begin
		{ The key for tick N is injected at cycle N-1 and reaches the stat loop
		  at cycle N (`SRC/GAME.PAS:1589`). If the previous injection was Esc
		  while a text window is active, `TextWindowSelect` consumes it now and
		  the interrupted cycle resumes (`SRC/TXTWIND.PAS:362-366`). }
		if TxtWind.OracleTextWindowActive and (OracleInputKey = Ord(KEY_ESCAPE)) then
			CloseTextWindow;
		InjectKeyForTick(cycle + 1);
		GamePlayLoop(false);
		if (cycle > TraceTick) and HasCheckpoint(cycle) then begin
			DumpScreen(cycle);
			if HasStateCheckpoint(cycle) then
				DumpState(cycle);
		end;
	end;

	VideoUninstall;
	Dispose(IoTmpBuf);
end.
