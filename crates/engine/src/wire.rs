//! Skippy's messages, read whole and kept as they are.

use std::io::{self, Read, Write};

use skippy_protocol::MAX_STAGE_FRAME_BYTES;
use skippy_protocol::binary::{
    StageStateHeader, StageWireMessage, WireMessageKind, read_stage_message_with_frame_budget,
    recv_ready, recv_reply, send_reply_ack, write_stage_message,
};
use vorqify_router::Frame;

/// Keeps a copy of everything that is read.
struct Copying<R> {
    from: R,
    copy: Vec<u8>,
}

impl<R: Read> Read for Copying<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.from.read(buffer)?;
        self.copy.extend_from_slice(&buffer[..count]);
        Ok(count)
    }
}

/// Read one message, with the engine's two numbers for the question.
pub fn read_message(reader: impl Read) -> io::Result<((u64, u64), Frame)> {
    let mut reader = Copying {
        from: reader,
        copy: Vec::new(),
    };
    let message = read_stage_message_with_frame_budget(&mut reader, MAX_STAGE_FRAME_BYTES)?;
    let stop = message.kind == WireMessageKind::Stop;
    let numbers = (message.request_id, message.session_id);
    Ok((
        numbers,
        Frame {
            data: reader.copy.into(),
            stop,
        },
    ))
}

pub fn read_reply(reader: impl Read) -> io::Result<Frame> {
    let mut reader = Copying {
        from: reader,
        copy: Vec::new(),
    };
    recv_reply(&mut reader)?;
    Ok(Frame {
        data: reader.copy.into(),
        stop: false,
    })
}

/// The last engine's first message on the connection that brings the words.
pub fn read_way_back(reader: impl Read) -> io::Result<(u64, u64)> {
    let message = read_stage_message_with_frame_budget(reader, MAX_STAGE_FRAME_BYTES)?;
    if message.kind != WireMessageKind::PredictionReturnOpen {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "expected the way back to open",
        ));
    }
    Ok((message.request_id, message.session_id))
}

/// The same message, for the first engine.
pub fn open_way_back((request_id, session_id): (u64, u64)) -> io::Result<Vec<u8>> {
    let kind = WireMessageKind::PredictionReturnOpen;
    let message = StageWireMessage {
        kind,
        pos_start: 0,
        token_count: 0,
        state: StageStateHeader::new(kind),
        request_id,
        session_id,
        sampling: None,
        chat_sampling_metadata: None,
        tokens: Vec::new(),
        positions: Vec::new(),
        activation: Vec::new(),
        readout_tokens: Vec::new(),
        raw_bytes: Vec::new(),
        trace_context: None,
    };
    let mut data = Vec::new();
    write_stage_message(&mut data, &message)?;
    Ok(data)
}

pub fn ack() -> Frame {
    let mut data = Vec::new();
    // Writing to memory cannot fail.
    let _ = send_reply_ack(&mut data);
    Frame {
        data: data.into(),
        stop: false,
    }
}

/// The word an engine greets every connection with.
pub fn read_ready(reader: impl Read) -> io::Result<()> {
    recv_ready(reader)
}

pub fn send_ready(writer: impl Write) -> io::Result<()> {
    skippy_protocol::binary::send_ready(writer)
}
