pub mod localization;

use flate2::read::GzDecoder;
use std::fs::File;
use std::sync::{Arc,Mutex};
use std::io::{self, BufReader,Read,Seek,SeekFrom};
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum LibError {
    #[error("io: {0}")]
    Io(#[from] io::Error),
    #[error("invalid lib header")]
    InvalidHeader,
    #[error("unsupported lib version {0}")]
    UnsupportedVersion(i32),
    #[error("index out of range")]
    IndexOutOfRange,
    #[error("bad offset")]
    BadOffset,
    #[error("corrupt image header")]
    CorruptImageHeader,
    #[error("decompress failed")]
    DecompressFailed,
    #[error("unexpected decompressed size")]
    BadDecompressedSize,
}

/// 只缓存索引和动作表。读取压缩字节后立即解锁，允许多线程并行解压同一库。
#[derive(Clone, Debug)]
pub struct LibFile {
    file:Arc<Mutex<File>>,
    size:u64,
    pub version: i32,
    pub count: i32,
    index_list: Arc<[u32]>,
    frames:Arc<[(u8,Frame)]>,
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Frame {
    pub start:i32,
    pub count:i32,
    pub skip:i32,
    pub interval:i32,
    pub reverse:bool,
    pub blend:bool,
}

impl Frame {
    pub fn index(&self,dir:u8,step:usize)->Option<usize> {
        if self.count<=0 || dir>=8 {return None}
        let at=(step%self.count as usize) as i32;
        let at=if self.reverse{self.count-1-at}else{at};
        let stride=self.count.checked_add(self.skip)?;
        let i=self.start.checked_add(stride.checked_mul(i32::from(dir))?)?.checked_add(at)?;
        usize::try_from(i).ok()
    }
}

#[derive(Clone, Copy,Debug,Default,PartialEq,Eq)]
pub struct ImageMeta {
    pub width:u16,
    pub height:u16,
    pub x:i16,
    pub y:i16,
    pub shadow_x:i16,
    pub shadow_y:i16,
    pub shadow:u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaskMeta {
    pub width: u16,
    pub height: u16,
    pub x: i16,
    pub y: i16,
}

#[derive(Clone, Debug)]
pub struct LibImage {
    pub width: u16,
    pub height: u16,
    pub x: i16,
    pub y: i16,
    pub shadow_x: i16,
    pub shadow_y: i16,
    pub shadow: u8,
    pub has_mask: bool,
    pub pixels_bgra: Vec<u8>,
    pub mask: Option<MaskMeta>,
    pub mask_bgra: Option<Vec<u8>>,
}

impl LibImage {
    pub fn into_rgba(mut self)->Vec<u8>{
        for pixel in self.pixels_bgra.chunks_exact_mut(4){pixel.swap(0,2)}
        self.pixels_bgra
    }
    pub fn pixels_rgba(&self) -> Vec<u8> {
        bgra_to_rgba(&self.pixels_bgra)
    }

    pub fn mask_rgba(&self) -> Option<Vec<u8>> {
        self.mask_bgra.as_ref().map(|v| bgra_to_rgba(v))
    }
}

fn int32(b:&[u8])->i32 {i32::from_le_bytes([b[0],b[1],b[2],b[3]])}

fn read_int(r:&mut impl Read)->Result<i32,LibError> {
    let mut bytes=[0;4]; r.read_exact(&mut bytes).map_err(|_|LibError::InvalidHeader)?;
    Ok(i32::from_le_bytes(bytes))
}

fn read_block(file:&mut File,size:u64,length:i32)->Result<Vec<u8>,LibError>{
    if length<=0 || length>128*1024*1024 || file.stream_position()? + length as u64>size {
        return Err(LibError::BadOffset);
    }
    let mut block=vec![0;length as usize];
    file.read_exact(&mut block)?;
    Ok(block)
}

impl LibFile {
    pub fn load(path:impl AsRef<Path>)->Result<Self,LibError>{
        let mut reader=BufReader::new(File::open(path)?);
        let size=reader.get_ref().metadata()?.len();
        let version=read_int(&mut reader)?;
        if version<2 {return Err(LibError::UnsupportedVersion(version))}
        let count=read_int(&mut reader)?;
        let frame_seek=if version>=3 {read_int(&mut reader)?}else{0};
        if !(0..=4_000_000).contains(&count) || count as u64*4+reader.stream_position()?>size {
            return Err(LibError::InvalidHeader)
        }
        let mut index_list=Vec::with_capacity(count as usize);
        for _ in 0..count {
            let offset=read_int(&mut reader)?;
            if offset<0 {return Err(LibError::InvalidHeader)}
            index_list.push(offset as u32);
        }
        let mut frames=Vec::new();
        if frame_seek<0 || (frame_seek>0 && (frame_seek as u64+4>size || (frame_seek as u64)<reader.stream_position()?)){
            return Err(LibError::InvalidHeader);
        }
        if frame_seek>0 {
            reader.seek(SeekFrom::Start(frame_seek as u64))?;
            let n=read_int(&mut reader)?;
            if !(0..=256).contains(&n){return Err(LibError::InvalidHeader)}
            for _ in 0..n {
                let mut data=[0;35];
                reader.read_exact(&mut data)?;
                frames.push((data[0], Frame{start:int32(&data[1..]),count:int32(&data[5..]),skip:int32(&data[9..]),
                    interval:int32(&data[13..]), reverse:data[33]!=0,blend:data[34]!=0}));
            }
        }
        Ok(Self{file:Arc::new(Mutex::new(reader.into_inner())),size,version,count,index_list:index_list.into(),frames:frames.into()})
    }

    pub fn frame(&self,action:u8)->Option<Frame>{
        self.frames.iter().find_map(|(a,f)|(*a==action).then_some(*f))
    }

    fn header(&self,index:usize,file:&mut File)->Result<(ImageMeta,i32),LibError>{
        let offset=u64::from(*self.index_list.get(index).ok_or(LibError::IndexOutOfRange)?);
        if offset==0 || offset+17>self.size {return Err(LibError::BadOffset)}
        file.seek(SeekFrom::Start(offset))?;
        let mut h=[0;17];file.read_exact(&mut h)?;
        let short=|i:usize|i16::from_le_bytes([h[i],h[i+1]]);
        let (w,hgt)=(short(0),short(2));
        let len=int32(&h[13..]);
        if !(1..=8192).contains(&w) || !(1..=8192).contains(&hgt) || i32::from(w)*i32::from(hgt)>32*1024*1024 || len<=0 {
            return Err(LibError::CorruptImageHeader)
        }
        Ok((ImageMeta{width:w as u16,height:hgt as u16,x:short(4),y:short(6),shadow_x:short(8),shadow_y:short(10),shadow:h[12]},len))
    }

    pub fn metadata(&self,index:usize)->Result<ImageMeta,LibError>{
        let mut f=self.file.lock().map_err(|_|LibError::BadOffset)?;
        self.header(index,&mut f).map(|(meta,_)|meta)
    }

    pub fn get_image(&self,index:usize)->Result<LibImage,LibError>{
        let (meta,data,mask)={
            let mut file=self.file.lock().map_err(|_|LibError::BadOffset)?;
            let (meta,len)=self.header(index,&mut file)?;
            let data=read_block(&mut file,self.size,len)?;
            let mask=if meta.shadow&128!=0 {
                // MImage 的遮罩有自己的压缩长度，不能拿主图的 Length 截断遮罩。
                let mut header=[0;12];
                file.read_exact(&mut header)?;
                let short=|i:usize|i16::from_le_bytes([header[i],header[i+1]]);
                let (w,h)=(short(0),short(2));
                if !(1..=8192).contains(&w) || !(1..=8192).contains(&h) || i32::from(w)*i32::from(h)>32*1024*1024 {
                    return Err(LibError::CorruptImageHeader);
                }
                let mask=MaskMeta{width:w as u16,height:h as u16,x:short(4),y:short(6)};
                Some((mask,read_block(&mut file,self.size,int32(&header[8..]))?))
            }else{None};
            (meta,data,mask)
        };
        let ImageMeta{width,height,x,y,shadow_x,shadow_y,shadow}=meta;
        let expected=usize::from(width)*usize::from(height)*4;
        let pixels_bgra=decompress(&data,expected)?;
        let (mask,mask_bgra)=match mask {
            Some((mask,bytes))=>{
                let length=usize::from(mask.width)*usize::from(mask.height)*4;
                (Some(mask),Some(decompress(&bytes,length)?))
            }
            None=>(None,None)
        };
        Ok(LibImage{width,height,x,y,shadow_x,shadow_y,shadow,has_mask:mask_bgra.is_some(),pixels_bgra,mask,mask_bgra})
    }
}

fn decompress(bytes:&[u8],expected:usize)->Result<Vec<u8>,LibError>{
    let mut out=Vec::with_capacity(expected);
    GzDecoder::new(bytes).take(expected as u64+1).read_to_end(&mut out).map_err(|_|LibError::DecompressFailed)?;
    if out.len()!=expected {return Err(LibError::BadDecompressedSize)}
    Ok(out)
}

fn bgra_to_rgba(bgra: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; bgra.len()];
    for (src, dst) in bgra.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
        dst[3] = src[3];
    }
    out
}
