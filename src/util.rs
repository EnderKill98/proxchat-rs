use std::io::{Read, Write};

#[allow(dead_code)]
pub trait WriteData: Write {
    fn write_u8(&mut self, data: u8) -> std::io::Result<()> {
        self.write_all(&[data])
    }

    fn write_i8(&mut self, data: i8) -> std::io::Result<()> {
        self.write_all(&[data as u8])
    }

    fn write_u16(&mut self, data: u16) -> std::io::Result<()> {
        self.write_all(&data.to_be_bytes())
    }

    fn write_i16(&mut self, data: i16) -> std::io::Result<()> {
        self.write_all(&data.to_be_bytes())
    }

    fn write_u32(&mut self, data: u32) -> std::io::Result<()> {
        self.write_all(&data.to_be_bytes())
    }

    fn write_i32(&mut self, data: i32) -> std::io::Result<()> {
        self.write_all(&data.to_be_bytes())
    }

    fn write_f32(&mut self, data: f32) -> std::io::Result<()> {
        self.write_all(&data.to_be_bytes())
    }

    fn write_f64(&mut self, data: f64) -> std::io::Result<()> {
        self.write_all(&data.to_be_bytes())
    }
    fn write_utf(&mut self, msg: String) -> std::io::Result<()> {
        self.write_u16(msg.len() as u16)?;
        self.write_all(msg.as_bytes())
    }
}
// impl WriteData for dyn Write {}
impl<W: Write + ?Sized> WriteData for W {}

#[allow(dead_code)]
pub trait ReadData: Read {
    fn read_u8(&mut self) -> std::io::Result<u8> {
        let mut buf = [0u8; 1];
        self.read_exact(&mut buf)?;
        Ok(buf[0])
    }

    fn read_i8(&mut self) -> std::io::Result<i8> {
        let mut buf = [0u8; 1];
        self.read_exact(&mut buf)?;
        Ok(buf[0] as i8)
    }

    fn read_u16(&mut self) -> std::io::Result<u16> {
        let mut buf = [0u8; 2];
        self.read_exact(&mut buf)?;
        Ok(u16::from_be_bytes(buf))
    }

    fn read_i16(&mut self) -> std::io::Result<i16> {
        let mut buf = [0u8; 2];
        self.read_exact(&mut buf)?;
        Ok(i16::from_be_bytes(buf))
    }

    fn read_u32(&mut self) -> std::io::Result<u32> {
        let mut buf = [0u8; 4];
        self.read_exact(&mut buf)?;
        Ok(u32::from_be_bytes(buf))
    }

    fn read_i32(&mut self) -> std::io::Result<i32> {
        let mut buf = [0u8; 4];
        self.read_exact(&mut buf)?;
        Ok(i32::from_be_bytes(buf))
    }

    fn read_f32(&mut self) -> std::io::Result<f32> {
        let mut bytes = [0u8; 4];
        self.read_exact(&mut bytes)?;
        Ok(f32::from_be_bytes(bytes))
    }

    fn read_f64(&mut self) -> std::io::Result<f64> {
        let mut bytes = [0u8; 8];
        self.read_exact(&mut bytes)?;
        Ok(f64::from_be_bytes(bytes))
    }
    fn read_utf(&mut self) -> std::io::Result<String> {
        let len = self.read_u16()?;
        let mut buf = vec![0u8; len as usize];
        self.read_exact(&mut buf)?;
        Ok(String::from_utf8(buf).unwrap())
    }
}
impl<R: Read + ?Sized> ReadData for R {}

