use glam::DVec3;
use std::io::{self, Cursor, Read, Write};
use brotli::BrotliCompress;
use brotli::enc::backward_references::BrotliEncoderMode;
use brotli::enc::BrotliEncoderParams;
use crate::util::{ReadData, WriteData};

pub enum Compression {
    None,
    Brotli,
}

impl Compression {
    pub fn get_id(&self) -> u8 {
        match self {
            Compression::None => 0,
            Compression::Brotli => 1,
        }
    }

    pub fn from_id(id: u8) -> Option<Self> {
        match id {
            0 => Some(Compression::None),
            1 => Some(Compression::Brotli),
            _ => None,
        }
    }
}

pub struct TextDisplayPacket {
    pub compression: Compression,
    pub commands: Vec<Box<dyn Command>>,
}

impl TextDisplayPacket {
    pub fn encode(&self, include_size: bool) -> io::Result<Vec<u8>> {
        if self.commands.len() >= 256 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "More than 256 commands in a single packet are not supported!",
            ));
        }

        // Encode array of commands with size
        let mut command_bytes = Cursor::new(Vec::new());
        command_bytes.write_u8(self.commands.len() as u8)?;
        for command in &self.commands {
            command.write_command(&mut command_bytes, include_size)?;
        }

        let mut output = Vec::new();
        output.write_u8(self.compression.get_id())?;
        match self.compression {
            Compression::None => {
                output.write_all(&command_bytes.into_inner())?;
            }
            Compression::Brotli => {
                let mut bparams = BrotliEncoderParams::default();
                bparams.mode = BrotliEncoderMode::BROTLI_MODE_TEXT;
                bparams.quality = 11;
                let mut compressed = Cursor::new(Vec::new());
                command_bytes.set_position(0);
                let _compressed_size = BrotliCompress(&mut command_bytes, &mut compressed, &bparams)?;
                let compressed = compressed.into_inner();
                if compressed.len() >= 32768 {
                    return Err(io::Error::new(
                        io::ErrorKind::Other,
                        "Encoded packet would have a way too big compressed size!",
                    ));
                }

                output.write_u16(compressed.len() as u16)?;
                output.write_all(&compressed)?;
            }
        }
        Ok(output)
    }

    pub fn decode(encoded: &[u8]) -> io::Result<Self> {
        let mut input = &encoded[..];
        let compression_id = input.read_u8()?;
        let compression = Compression::from_id(compression_id).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "Unknown compression ID!")
        })?;

        match compression {
            Compression::None => {
                let commands = Self::read_commands(&mut input)?;
                Ok(TextDisplayPacket {
                    compression,
                    commands,
                })
            }
            Compression::Brotli => {
                let compressed_size = input.read_u16()?;
                let mut compressed = vec![0; compressed_size as usize];
                input.read_exact(&mut compressed)?;

                let mut decompressed = Vec::new();
                let mut reader = brotli::Decompressor::new(&compressed[..], 4096);
                let mut buffer = [0; 4096];
                let mut total = 0;
                let max_decompression_size = 1024 * 10; // 10 KiB
                while let Ok(count) = reader.read(&mut buffer) {
                    if count == 0 {
                        break;
                    }
                    total += count;
                    if total > max_decompression_size {
                        return Err(io::Error::new(
                            io::ErrorKind::Other,
                            format!(
                                "Decompressed data would have been over the internal limit ({} bytes). Decompression was aborted to mitigate \"Zip Bomb\" or other harmful actions.",
                                max_decompression_size
                            ),
                        ));
                    }
                    decompressed.extend_from_slice(&buffer[..count]);
                }

                let commands = Self::read_commands(&mut &decompressed[..])?;
                Ok(TextDisplayPacket {
                    compression,
                    commands,
                })
            }
        }
    }

    fn read_commands<R: Read>(reader: &mut R) -> io::Result<Vec<Box<dyn Command>>> {
        let command_count = reader.read_u8()? as usize;
        let mut commands = Vec::with_capacity(command_count);
        for _ in 0..command_count {
            commands.push(read_command(reader)?.unwrap());
        }
        Ok(commands)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RelativePos {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl RelativePos {
    pub fn validate(&self) -> Result<(), String> {
        if self.x < -48.0 || self.x > 48.0 {
            return Err(format!(
                "RelativePos.x must be within -48 to 48, but is {}",
                self.x
            ));
        }
        if self.y < -24.0 || self.y > 24.0 {
            return Err(format!(
                "RelativePos.y must be within -24 to 24, but is {}",
                self.y
            ));
        }
        if self.z < -48.0 || self.z > 48.0 {
            return Err(format!(
                "RelativePos.z must be within -48 to 48, but is {}",
                self.z
            ));
        }
        Ok(())
    }

    pub fn to_int(&self) -> i32 {
        self.validate().unwrap();
        let x_int = ((self.x + 48.0) * 20.0) as i32; // 11 bits
        let y_int = ((self.y + 24.0) * 20.0) as i32; // 10 bits
        let z_int = ((self.z + 48.0) * 20.0) as i32; // 11 bits
        (x_int << (11 + 10)) | (y_int << 11) | z_int
    }

    pub fn from_int(rel_pos_int: i32) -> Self {
        let eleven_bit_mask = 2048 - 1;
        let ten_bit_mask = 1024 - 1;

        let x_int = (rel_pos_int >> (11 + 10)) & eleven_bit_mask;
        let y_int = (rel_pos_int >> 11) & ten_bit_mask;
        let z_int = rel_pos_int & eleven_bit_mask;

        RelativePos {
            x: (x_int as f32 / 20.0) - 48.0,
            y: (y_int as f32 / 20.0) - 24.0,
            z: (z_int as f32 / 20.0) - 48.0,
        }
    }

    pub fn from_relative_pos(rel_pos: glam::Vec3) -> Self {
        RelativePos {
            x: rel_pos.x,
            y: rel_pos.y,
            z: rel_pos.z,
        }
    }

    pub fn from_absolute_pos(anchor_pos: glam::Vec3, abs_pos: glam::Vec3) -> Self {
        Self::from_relative_pos(abs_pos - anchor_pos)
    }
}

pub trait Command {

    fn id(&self) -> u8;

    fn write_content(&self, out: &mut Cursor<Vec<u8>>) -> Result<(), std::io::Error>;

    fn write_command(&self, out: &mut Cursor<Vec<u8>>, include_size: bool) -> Result<(), std::io::Error> {
        let mut id = self.id();

        if include_size {
            id |= 128;

            let mut buffer = Cursor::new(Vec::new());
            self.write_content(&mut buffer)?;
            let content = buffer.into_inner();

            if content.len() > 255 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "Can't write command that includes size, because the content is bigger than 255 bytes!",
                ));
            }

            out.write_all(&[id])?;
            out.write_all(&[content.len() as u8])?;
            out.write_all(&content)?;
        } else {
            out.write_all(&[id])?;
            self.write_content(out)?;
        }

        Ok(())
    }


    fn read_content<R: Read>(in_stream: &mut R) -> Result<Box<dyn Command>, std::io::Error> where Self: Sized;
}

fn read_command<R: Read>(in_stream: &mut R) -> io::Result<Option<Box<dyn Command>>> {
    let id = in_stream.read_u8()?;
    let has_size = (id & 128) != 0;
    let size = if has_size {
        Some(in_stream.read_u8()? as usize)
    } else {
        None
    };

    match id {
        1 => Ok(Some(SetAnchorPos::read_content(in_stream)?)),
        2 => Ok(Some(SetRelativePos::read_content(in_stream)?)),
        3 => Ok(Some(SetText::read_content(in_stream)?)),
        4 => Ok(Some(SetRemovalTimeout::read_content(in_stream)?)),
        5 => Ok(Some(SetBillboardMode::read_content(in_stream)?)),
        6 => Ok(Some(SetDisplayWidth::read_content(in_stream)?)),
        7 => Ok(Some(SetDisplayHeight::read_content(in_stream)?)),
        8 => Ok(Some(SetDisplayWidthAndHeight::read_content(in_stream)?)),
        9 => Ok(Some(SetYaw::read_content(in_stream)?)),
        0 => Ok(Some(SetPitch::read_content(in_stream)?)),
        11 => Ok(Some(SetYawAndPitch::read_content(in_stream)?)),
        12 => Ok(Some(SetViewDistance::read_content(in_stream)?)),
        13 => Ok(Some(SetBackground::read_content(in_stream)?)),
        14 => Ok(Some(SetTextOpacity::read_content(in_stream)?)),
        16 => Ok(Some(SetDisplayFlags::read_content(in_stream)?)),
        17 => Ok(Some(SetLineWidth::read_content(in_stream)?)),
        _ => {
            if has_size {
                let mut throwaway = vec![0; size.unwrap()];
                in_stream.read_exact(&mut throwaway)?;
                // Log warning: Read an unsupported TextDisplay Command, which was discarded.
                Ok(None)
            } else {
                Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("Unknown Command Id (and can't skip due to no size): {}", id),
                ))
            }
        }
    }

}

#[derive(Clone, Debug, PartialEq)]
pub struct SetAnchorPos {
    pub anchor_pos: DVec3,
}

impl Command for SetAnchorPos {
    fn id(&self) -> u8 {
        1
    }

    fn write_content(&self, out: &mut Cursor<Vec<u8>>) -> Result<(), std::io::Error> {
        out.write_f64(self.anchor_pos.x)?;
        out.write_f64(self.anchor_pos.y)?;
        out.write_f64(self.anchor_pos.z)?;
        Ok(())
    }

    fn read_content<R: Read>(in_stream: &mut R) -> Result<Box<dyn Command>, std::io::Error> {
        Ok(Box::new(SetAnchorPos {
            anchor_pos: DVec3 {
                x: in_stream.read_f64()?,
                y: in_stream.read_f64()?,
                z: in_stream.read_f64()?,
            },
        }))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetRelativePos {
    pub rel_pos: RelativePos,
}

impl Command for SetRelativePos {
    fn id(&self) -> u8 {
        2
    }

    fn write_content(&self, out: &mut Cursor<Vec<u8>>) -> Result<(), std::io::Error> {
        out.write_all(&self.rel_pos.to_int().to_be_bytes())?;
        Ok(())
    }

    fn read_content<R: Read>(in_stream: &mut R) -> Result<Box<dyn Command>, std::io::Error> {
        Ok(Box::new(SetRelativePos {
            rel_pos: RelativePos::from_int(in_stream.read_i32()? as i32),
        }))
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct SetText {
    pub text: String,
}

impl Command for SetText {
    fn id(&self) -> u8 {
        3
    }

    fn write_content(&self, out: &mut Cursor<Vec<u8>>) -> Result<(), std::io::Error> {
        out.write_utf(self.text.clone())?;
        Ok(())
    }

    fn read_content<R: Read>(in_stream: &mut R) -> Result<Box<dyn Command>, std::io::Error> {
        Ok(Box::new(SetText {
            text: in_stream.read_utf()?,
        }))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetRemovalTimeout {
    pub removal_timeout_millis: i32,
}

impl Command for SetRemovalTimeout {
    fn id(&self) -> u8 {
        4
    }

    fn write_content(&self, out: &mut Cursor<Vec<u8>>) -> Result<(), std::io::Error> {
        if self.removal_timeout_millis < 500 || self.removal_timeout_millis > 120 * 1000 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!(
                    "Timeout is not in range of 0.5s to 120s: {}",
                    self.removal_timeout_millis
                ),
            ));
        }
        out.write_all(&[((self.removal_timeout_millis - 500) / 500) as u8])?;
        Ok(())
    }

    fn read_content<R: Read>(in_stream: &mut R) -> Result<Box<dyn Command>, std::io::Error> {
        let timeout_int = in_stream.read_u8()? as i32;
        let millis = 500 + timeout_int * 500;
        Ok(Box::new(SetRemovalTimeout {
            removal_timeout_millis: millis,
        }))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetBillboardMode {
    pub mode: BillboardMode,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BillboardMode {
    Fixed,
    Vertical,
    Horizontal,
    Center,
}

impl Command for SetBillboardMode {
    fn id(&self) -> u8 {
        5
    }

    fn write_content(&self, out: &mut Cursor<Vec<u8>>) -> Result<(), std::io::Error> {
        let mode_id = match self.mode {
            BillboardMode::Fixed => 0,
            BillboardMode::Vertical => 1,
            BillboardMode::Horizontal => 2,
            BillboardMode::Center => 3,
        };
        out.write_all(&[mode_id])?;
        Ok(())
    }

    fn read_content<R: Read>(in_stream: &mut R) -> Result<Box<dyn Command>, std::io::Error> {
        let mode_id = in_stream.read_u8()?;
        let mode = match mode_id {
            0 => BillboardMode::Fixed,
            1 => BillboardMode::Vertical,
            2 => BillboardMode::Horizontal,
            3 => BillboardMode::Center,
            _ => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "Unexpected mode ID!",
                ));
            }
        };
        Ok(Box::new(SetBillboardMode { mode }))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetDisplayWidth {
    pub display_width: f32,
}

impl Command for SetDisplayWidth {
    fn id(&self) -> u8 {
        6
    }

    fn write_content(&self, out: &mut Cursor<Vec<u8>>) -> Result<(), std::io::Error> {
        if self.display_width < 0.0 || self.display_width > 255.0 / 20.0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("DisplayWidth must be between 0.0 and {}", 255.0 / 20.0),
            ));
        }
        out.write_all(&[(self.display_width * 20.0) as u8])?;
        Ok(())
    }

    fn read_content<R: Read>(in_stream: &mut R) -> Result<Box<dyn Command>, std::io::Error> {
        let width_int = in_stream.read_u8()?;
        Ok(Box::new(SetDisplayWidth {
            display_width: width_int as f32 / 20.0,
        }))
    }
}

pub struct SetDisplayHeight {
    display_height: f32,
}

impl Command for SetDisplayHeight {
    fn id(&self) -> u8 {
        7
    }

    fn write_content(&self, out: &mut Cursor<Vec<u8>>) -> Result<(), std::io::Error> {
        if self.display_height < 0.0 || self.display_height > 255.0 / 20.0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("DisplayHeight must be between 0.0 and {}", 255.0 / 20.0),
            ));
        }
        out.write_all(&[(self.display_height * 20.0) as u8])?;
        Ok(())
    }

    fn read_content<R: Read>(in_stream: &mut R) -> Result<Box<dyn Command>, std::io::Error> {
        let height_int = in_stream.read_u8()?;
        Ok(Box::new(SetDisplayHeight {
            display_height: height_int as f32 / 20.0,
        }))
    }
}

pub struct SetDisplayWidthAndHeight {
    display_width: f32,
    display_height: f32,
}

impl Command for SetDisplayWidthAndHeight {
    fn id(&self) -> u8 {
        8
    }

    fn write_content(&self, out: &mut Cursor<Vec<u8>>) -> Result<(), std::io::Error> {
        if self.display_width < 0.0 || self.display_width > 255.0 / 20.0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("DisplayWidth must be between 0.0 and {}", 255.0 / 20.0),
            ));
        }
        if self.display_height < 0.0 || self.display_height > 255.0 / 20.0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("DisplayHeight must be between 0.0 and {}", 255.0 / 20.0),
            ));
        }
        out.write_all(&[(self.display_width * 20.0) as u8])?;
        out.write_all(&[(self.display_height * 20.0) as u8])?;
        Ok(())
    }

    fn read_content<R: Read>(in_stream: &mut R) -> Result<Box<dyn Command>, std::io::Error> {
        let width_int = in_stream.read_u8()?;
        let height_int = in_stream.read_u8()?;
        Ok(Box::new(SetDisplayWidthAndHeight {
            display_width: width_int as f32 / 20.0,
            display_height: height_int as f32 / 20.0,
        }))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetYaw {
    pub yaw: f32,
}

impl Command for SetYaw {
    fn id(&self) -> u8 {
        9
    }

    fn write_content(&self, out: &mut Cursor<Vec<u8>>) -> Result<(), std::io::Error> {
        let mut yaw = self.yaw;
        if yaw > 180.0 {
            yaw -= 180.0;
        }
        if yaw < -180.0 || yaw > 180.0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Yaw must be between -180 and 180",
            ));
        }
        out.write_all(&(((yaw + 180.0) * 150.0).round() as u16).to_be_bytes())?;
        Ok(())
    }

    fn read_content<R: Read>(in_stream: &mut R) -> Result<Box<dyn Command>, std::io::Error> {
        let yaw_ushort = u16::from_be_bytes([in_stream.read_u8()?, in_stream.read_u8()?]) as f32;
        Ok(Box::new(SetYaw {
            yaw: (yaw_ushort / 150.0) - 180.0,
        }))
    }
}

pub struct SetPitch {
    pitch: f32,
}

impl Command for SetPitch {
    fn id(&self) -> u8 {
        10
    }

    fn write_content(&self, out: &mut Cursor<Vec<u8>>) -> Result<(), std::io::Error> {
        if self.pitch < -90.0 || self.pitch > 90.0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Pitch must be between -90 and 90",
            ));
        }
        out.write_all(&(((self.pitch + 90.0) * 300.0).round() as u16).to_be_bytes())?;
        Ok(())
    }

    fn read_content<R: Read>(in_stream: &mut R) -> Result<Box<dyn Command>, std::io::Error> {
        let pitch_ushort = u16::from_be_bytes([in_stream.read_u8()?, in_stream.read_u8()?]) as f32;
        Ok(Box::new(SetPitch {
            pitch: (pitch_ushort / 300.0) - 90.0,
        }))
    }
}

pub struct SetYawAndPitch {
    yaw: f32,
    pitch: f32,
}

impl Command for SetYawAndPitch {
    fn id(&self) -> u8 {
        11
    }

    fn write_content(&self, out: &mut Cursor<Vec<u8>>) -> Result<(), std::io::Error> {
        let mut yaw = self.yaw;
        if yaw > 180.0 {
            yaw -= 180.0;
        }
        if yaw < -180.0 || yaw > 180.0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Yaw must be between -180 and 180",
            ));
        }
        if self.pitch < -90.0 || self.pitch > 90.0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Pitch must be between -90 and 90",
            ));
        }
        out.write_all(&(((yaw + 180.0) * 150.0).round() as u16).to_be_bytes())?;
        out.write_all(&(((self.pitch + 90.0) * 300.0).round() as u16).to_be_bytes())?;
        Ok(())
    }

    fn read_content<R: Read>(in_stream: &mut R) -> Result<Box<dyn Command>, std::io::Error> {
        let yaw_ushort = u16::from_be_bytes([in_stream.read_u8()?, in_stream.read_u8()?]) as f32;
        let pitch_ushort = u16::from_be_bytes([in_stream.read_u8()?, in_stream.read_u8()?]) as f32;
        Ok(Box::new(SetYawAndPitch {
            yaw: (yaw_ushort / 150.0) - 180.0,
            pitch: (pitch_ushort / 300.0) - 90.0,
        }))
    }
}

pub struct SetViewDistance {
    view_distance: f32,
}

impl Command for SetViewDistance {
    fn id(&self) -> u8 {
        12
    }

    fn write_content(&self, out: &mut Cursor<Vec<u8>>) -> Result<(), std::io::Error> {
        if self.view_distance < 0.0 || self.view_distance > 255.0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "ViewDistance must be between 0 and 255",
            ));
        }
        out.write_all(&[self.view_distance as u8])?;
        Ok(())
    }

    fn read_content<R: Read>(in_stream: &mut R) -> Result<Box<dyn Command>, std::io::Error> {
        Ok(Box::new(SetViewDistance {
            view_distance: in_stream.read_u8()? as f32,
        }))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetBackground {
    pub background_argb: i32,
}

impl Command for SetBackground {
    fn id(&self) -> u8 {
        13
    }

    fn write_content(&self, out: &mut Cursor<Vec<u8>>) -> Result<(), std::io::Error> {
        out.write_all(&self.background_argb.to_be_bytes())?;
        Ok(())
    }

    fn read_content<R: Read>(in_stream: &mut R) -> Result<Box<dyn Command>, std::io::Error> {
        let background_argb = i32::from_be_bytes([
            in_stream.read_u8()?,
            in_stream.read_u8()?,
            in_stream.read_u8()?,
            in_stream.read_u8()?,
        ]);
        Ok(Box::new(SetBackground { background_argb }))
    }
}

pub struct SetTextOpacity {
    text_opacity: u8,
}

impl Command for SetTextOpacity {
    fn id(&self) -> u8 {
        14
    }

    fn write_content(&self, out: &mut Cursor<Vec<u8>>) -> Result<(), std::io::Error> {
        out.write_all(&[self.text_opacity])?;
        Ok(())
    }

    fn read_content<R: Read>(in_stream: &mut R) -> Result<Box<dyn Command>, std::io::Error> {
        let text_opacity = in_stream.read_u8()?;
        Ok(Box::new(SetTextOpacity { text_opacity }))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetMinWidth {
    pub min_width: f32,
}

impl Command for SetMinWidth {
    fn id(&self) -> u8 {
        15
    }

    fn write_content(&self, out: &mut Cursor<Vec<u8>>) -> Result<(), std::io::Error> {
        if self.min_width < 0.0 || self.min_width > 255.0 / 20.0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("MinWidth must be between 0.0 and {}", 255.0 / 20.0),
            ));
        }
        out.write_all(&[(self.min_width * 20.0) as u8])?;
        Ok(())
    }

    fn read_content<R: Read>(in_stream: &mut R) -> Result<Box<dyn Command>, std::io::Error> {
        let width_int = in_stream.read_u8()?;
        Ok(Box::new(Self {
            min_width: width_int as f32 / 20.0,
        }))
    }
}



#[derive(Clone, Debug, PartialEq)]
pub struct SetDisplayFlags {
    pub shadow: bool,
    pub see_through: bool,
    pub default_background: bool,
    pub text_alignment: TextAlignment,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TextAlignment {
    Center,
    Left,
    Right,
}

impl Command for SetDisplayFlags {
    fn id(&self) -> u8 {
        16
    }

    fn write_content(&self, out: &mut Cursor<Vec<u8>>) -> Result<(), std::io::Error> {
        let mut flags: u8 = 0;
        if self.shadow {
            flags |= 1;
        }
        if self.see_through {
            flags |= 2;
        }
        if self.default_background {
            flags |= 4;
        }
        match self.text_alignment {
            TextAlignment::Left => flags |= 8,
            TextAlignment::Right => flags |= 16,
            TextAlignment::Center => (),
        }
        out.write_all(&[flags])?;
        Ok(())
    }

    fn read_content<R: Read>(in_stream: &mut R) -> Result<Box<dyn Command>, std::io::Error> {
        let flags = in_stream.read_u8()?;
        Ok(Box::new(Self {
            shadow: (flags & 1) != 0,
            see_through: (flags & 2) != 0,
            default_background: (flags & 4) != 0,
            text_alignment: if (flags & 8) != 0 {
                TextAlignment::Left
            } else if (flags & 16) != 0 {
                TextAlignment::Right
            } else {
                TextAlignment::Center
            },
        }))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetLineWidth {
    pub line_width: u8,
}

impl Command for SetLineWidth {
    fn id(&self) -> u8 {
        17
    }

    fn write_content(&self, out: &mut Cursor<Vec<u8>>) -> Result<(), std::io::Error> {
        out.write_all(&[self.line_width])?;
        Ok(())
    }

    fn read_content<R: Read>(in_stream: &mut R) -> Result<Box<dyn Command>, std::io::Error> {
        let line_width = in_stream.read_u8()?;
        Ok(Box::new(SetLineWidth { line_width }))
    }
}
//
// use std::collections::HashSet;
// use std::sync::{Arc, Mutex};
// use uuid::Uuid;
//
//
//
// pub struct State {
//     position: DVec3,
//     owner_uuid: Uuid,
//     entity: Option<TextDisplayEntity>,
//     removal_timeout_millis: u64,
//     last_touched_at_nanos: u64,
// }
//
// impl State {
//     pub fn new(owner_uuid: Uuid, position: DVec3) -> Arc<Mutex<Self>> {
//         let state = Arc::new(Mutex::new(Self {
//             position,
//             owner_uuid,
//             entity: None,
//             removal_timeout_millis: 10 * 1000,
//             last_touched_at_nanos: State::current_time_nanos(),
//         }));
//         STATE_SET.lock().unwrap().insert(Arc::clone(&state));
//         state
//     }
//
//     fn current_time_nanos() -> u64 {
//         // Using std::time::Instant for monotonic timing
//         std::time::Instant::now().elapsed().as_nanos() as u64
//     }
//
//     pub fn touch(&mut self) {
//         self.last_touched_at_nanos = State::current_time_nanos();
//     }
//
//     fn remove_entity(&mut self, world: &mut ClientWorld) {
//         if let Some(entity) = self.entity.take() {
//             world.remove_entity(entity.id);
//         }
//     }
//
//     fn spawn_entity(&mut self, world: &mut ClientWorld) {
//         self.remove_entity(world);
//
//         if let Some(entity_id) = world.find_suitable_entity_id() {
//             let mut entity = TextDisplayEntity::new(entity_id, self.position.clone());
//             world.add_entity(entity.clone());
//             self.entity = Some(entity);
//         } else {
//             panic!("Failed to find new suitable entity id for ProxChat TextDisplay Entity");
//         }
//     }
//
//     pub fn get_entity(&mut self, world: &mut ClientWorld) -> &TextDisplayEntity {
//         if let Some(entity) = &self.entity {
//             if entity.world_id != world.world_id {
//                 self.remove_entity(world);
//                 self.spawn_entity(world);
//             }
//         } else {
//             self.spawn_entity(world);
//         }
//         self.entity.as_ref().unwrap()
//     }
//
//     pub fn handle(&mut self, world: &mut ClientWorld, sender_uuid: Uuid, command: Command) {
//         self.touch();
//         self.owner_uuid = sender_uuid;
//
//         match command {
//             Command::SetRemovalTimeout(timeout) => self.removal_timeout_millis = timeout,
//             Command::SetText(text) => {
//                 if text.is_empty() {
//                     self.remove_entity(world);
//                 } else {
//                     self.get_entity(world).set_text(text);
//                 }
//             }
//             Command::SetBillboardMode(mode) => self.get_entity(world).set_billboard_mode(mode),
//             Command::SetDisplayWidth(width) => self.get_entity(world).set_display_width(width),
//             Command::SetDisplayHeight(height) => self.get_entity(world).set_display_height(height),
//             Command::SetDisplayWidthAndHeight(width, height) => {
//                 let entity = self.get_entity(world);
//                 entity.set_display_width(width);
//                 entity.set_display_height(height);
//             }
//             Command::SetYaw(yaw) => self.get_entity(world).set_yaw(yaw),
//             Command::SetPitch(pitch) => self.get_entity(world).set_pitch(pitch),
//             Command::SetYawAndPitch(yaw, pitch) => {
//                 let entity = self.get_entity(world);
//                 entity.set_yaw(yaw);
//                 entity.set_pitch(pitch);
//             }
//             Command::SetViewDistance(view_distance) => {
//                 self.get_entity(world).set_view_distance(view_distance);
//             }
//             Command::SetBackground(background_argb) => {
//                 self.get_entity(world).set_background(background_argb);
//             }
//             Command::SetTextOpacity(opacity) => {
//                 self.get_entity(world).set_text_opacity(opacity);
//             }
//             Command::SetDisplayFlags(flags) => {
//                 self.get_entity(world).set_display_flags(flags);
//             }
//             Command::SetLineWidth(line_width) => {
//                 self.get_entity(world).set_line_width(line_width);
//             }
//             Command::SetAnchorPos(_) | Command::SetRelativePos(_) => {
//                 panic!("These commands should not be passed to a specific State!");
//             }
//         }
//     }
//
//     pub fn should_remove_this(&self) -> bool {
//         State::current_time_nanos() - self.last_touched_at_nanos
//             > self.removal_timeout_millis * 1_000_000
//     }
//
//     pub fn remove_this(state: Arc<Mutex<State>>, world: &mut ClientWorld) {
//         state.lock().unwrap().remove_entity(world);
//         STATE_SET.lock().unwrap().retain(|s| !Arc::ptr_eq(s, &state));
//     }
//
//     pub fn find(position: &DVec3) -> Option<Arc<Mutex<State>>> {
//         STATE_SET.lock().unwrap().iter().find(|state| {
//             state.lock().unwrap().position.squared_distance_to(position) <= 0.1_f64.powi(2)
//         }).map(Arc::clone)
//     }
//
//     pub fn tick_all(world: Option<&mut ClientWorld>) {
//         let mut removed_states = Vec::new();
//
//         for state in STATE_SET.lock().unwrap().iter() {
//             if state.lock().unwrap().should_remove_this() || world.is_none() {
//                 removed_states.push(Arc::clone(state));
//             }
//         }
//
//         for state in removed_states {
//             State::remove_this(state, world.unwrap());
//         }
//     }
// }
//
// lazy_static::lazy_static! {
//     static ref STATE_SET: Mutex<HashSet<Arc<Mutex<State>>>> = Mutex::new(HashSet::new());
// }
//
// #[derive(Clone, Debug)]
// pub struct TextDisplayEntity {
//     pub id: u32,
//     pub position: DVec3,
//     // other fields may include world_id, billboard_mode, etc.
// }
//
// impl TextDisplayEntity {
//     pub fn new(id: u32, position: DVec3) -> Self {
//         Self {
//             id,
//             position,
//             // Add initialization for other fields
//         }
//     }
//
//     pub fn set_text(&mut self, _text: String) {
//         // Implementation
//     }
//
//     pub fn set_billboard_mode(&mut self, _mode: String) {
//         // Implementation
//     }
//
//     pub fn set_display_width(&mut self, _width: f32) {
//         // Implementation
//     }
//
//     pub fn set_display_height(&mut self, _height: f32) {
//         // Implementation
//     }
//
//     pub fn set_yaw(&mut self, _yaw: f32) {
//         // Implementation
//     }
//
//     pub fn set_pitch(&mut self, _pitch: f32) {
//         // Implementation
//     }
//
//     pub fn set_view_distance(&mut self, _distance: f32) {
//         // Implementation
//     }
//
//     pub fn set_background(&mut self, _argb: i32) {
//         // Implementation
//     }
//
//     pub fn set_text_opacity(&mut self, _opacity: u8) {
//         // Implementation
//     }
//
//     pub fn set_display_flags(&mut self, _flags: u8) {
//         // Implementation
//     }
//
//     pub fn set_line_width(&mut self, _line_width: u8) {
//         // Implementation
//     }
// }
//
// pub struct ClientWorld {
//     pub world_id: u32,
// }
//
// impl ClientWorld {
//     pub fn remove_entity(&mut self, _id: u32) {
//         // Implementation
//     }
//
//     pub fn add_entity(&mut self, _entity: TextDisplayEntity) {
//         // Implementation
//     }
//
//     pub fn find_suitable_entity_id(&self) -> Option<u32> {
//         // Implementation to find and return an unused entity ID
//         Some(1) // Placeholder
//     }
// }
//
// pub enum Command {
//     SetRemovalTimeout(u64),
//     SetText(String),
//     SetBillboardMode(String),
//     SetDisplayWidth(f32),
//     SetDisplayHeight(f32),
//     SetDisplayWidthAndHeight(f32, f32),
//     SetYaw(f32),
//     SetPitch(f32),
//     SetYawAndPitch(f32, f32),
//     SetViewDistance(f32),
//     SetBackground(i32),
//     SetTextOpacity(u8),
//     SetDisplayFlags(u8),
//     SetLineWidth(u8),
//     SetAnchorPos,
//     SetRelativePos,
// }
