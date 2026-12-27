//! O QUE VEIO DO SMOOTH (https://github.com/fursonek/smooth), a barra e o gerenciador de janelas
//! de fursonek. Os nomes ficam como lá, para comparar com o original ser fácil.
//!
//! `miniaturas` é MIT ou Apache-2.0; `janelas` e `busca` são GPL-3.0-only, e é por elas que o Matrix
//! também é.
/// O vidro da barra (`barra_vidro`): MIT ou Apache-2.0.
#[allow(dead_code)]
pub mod cores;
#[allow(dead_code)]
pub mod efeito;
#[allow(dead_code)]
pub mod gfx;
#[allow(dead_code)]
pub mod molas;
#[allow(dead_code)]
pub mod pecas;
#[allow(dead_code)]
pub mod pincel;
#[allow(dead_code)]
pub mod vidro;
pub mod busca;
pub mod janelas;
#[allow(dead_code)]
pub mod miniaturas;

// Copiado do Smooth, de fursonek (https://github.com/fursonek/smooth), commit 70c336c: `crates/shapes/src/geom.rs`
// Copyright (c) 2026 Smooth contributors. Licença: MIT OR Apache-2.0
// Modificado em 26/12/2026 para o Matrix: só o que as miniaturas e as janelas usam.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }
    pub fn cy(&self) -> f32 {
        self.y + self.h / 2.0
    }
    pub fn inset(&self, dx: f32, dy: f32) -> Rect {
        rect(self.x + dx, self.y + dy, (self.w - 2.0 * dx).max(0.0), (self.h - 2.0 * dy).max(0.0))
    }
    pub fn offset(&self, dx: f32, dy: f32) -> Rect {
        rect(self.x + dx, self.y + dy, self.w, self.h)
    }
    pub fn center(&self, w: f32, h: f32) -> Rect {
        rect(self.cx() - w / 2.0, self.cy() - h / 2.0, w, h)
    }
}
